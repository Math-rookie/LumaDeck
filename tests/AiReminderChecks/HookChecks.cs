using System.IO;
using System.Text;
using System.Text.Json.Nodes;

namespace BrimDeck;

internal static class HookChecks
{
    internal static void Run(string root)
    {
        var home = Directory.CreateDirectory(Path.Combine(root, "hook-fixture")).FullName;
        var path = Path.Combine(home, "hooks.json");
        // These are inert command strings. No executable is opened or started.
        string exe = Path.Combine(Path.GetPathRoot(home)!, "Demo", "LumaDeck.exe");
        string spaced = Path.Combine(home, "Demo App", "LumaDeck.exe");
        string Backup() => Directory.CreateDirectory(Path.Combine(home, Guid.NewGuid().ToString("N"))).FullName;
        static void Check(bool ok, string name)
        {
            if (!ok) throw new InvalidOperationException("AI hooks: " + name);
        }
        JsonObject Read() => JsonNode.Parse(File.ReadAllText(path))!.AsObject();
        void Refused(string provider, string binary)
        {
            var bytes = File.ReadAllBytes(path);
            var backup = Backup();
            Check(!AiReminderHooks.Inspect(provider, path, binary).CanChange, "blocked detection");
            foreach (var connect in new[] { true, false })
                Check(!AiReminderHooks.Change(provider, path, binary, connect, backup).CanChange, "blocked edit");
            Check(bytes.SequenceEqual(File.ReadAllBytes(path)), "conflict preserved");
            Check(!Directory.EnumerateFileSystemEntries(backup).Any(), "no writes on refusal");
        }

        Check(!File.Exists(path), "private fresh fixture");
        var first = AiReminderHooks.Inspect("codex", path, exe);
        Check(!first.Connected && first.CanChange && !File.Exists(path), "detection never writes");
        Check(AiReminderHooks.Change("codex", path, exe, true, Backup()).Connected, "new file");
        var only = Read();
        var codex = only["hooks"]!["PermissionRequest"]![0]!["hooks"]!.AsArray();
        var command = codex[0]!.AsObject();
        Check(command.Count == 3 && command["command"]!.GetValue<string>() == exe + " --ai-hook codex approval"
            && command["type"]!.GetValue<string>() == "command" && command["timeout"]!.GetValue<int>() == 3, "permission metadata only");
        Check(only.Count == 1 && only["hooks"]!.AsObject().Count == 1, "no trust writes");
        codex.Add(new JsonObject { ["command"] = "other", ["type"] = "command" });
        File.WriteAllText(path, only.ToJsonString());
        Check(!AiReminderHooks.Change("codex", path, exe, false, Backup()).Connected, "remove exact handler");
        var remaining = Read()["hooks"]!["PermissionRequest"]![0]!["hooks"]!.AsArray();
        Check(remaining.Count == 1 && remaining[0]!["command"]!.GetValue<string>() == "other", "adjacent command survives");

        foreach (var provider in new[] { "codex", "antigravity" })
        {
            string original = provider == "codex"
                ? """{"description":"保留配置","hooks":{"Stop":[{"hooks":[{"type":"command","command":"other"}]}],"PermissionRequest":[{"matcher":"Bash","hooks":[{"type":"command","command":"mine"}]}]}}"""
                : """{"Custom":{"Stop":[{"type":"command","command":"保留配置"}]}}""";
            foreach (var bin in new[] { exe, spaced })
            {
                File.WriteAllText(path, original, new UTF8Encoding(true));
                var before = File.ReadAllBytes(path);
                var backup = Backup();
                var result = AiReminderHooks.Change(provider, path, bin, true, backup);
                Check(result.Connected && result.CanChange && AiReminderHooks.Inspect(provider, path, bin).Connected, "add and rediscover");
                Check(File.ReadAllBytes(Path.Combine(backup, provider + "-hooks.json")).SequenceEqual(before), "exact backup");
                var after = File.ReadAllBytes(path);
                Check(after.AsSpan().StartsWith(Encoding.UTF8.Preamble), "BOM retained");
                var json = Read();
                var binary = bin == spaced ? $"\"{bin}\"" : bin;
                if (provider == "codex")
                {
                    var groups = json["hooks"]!["PermissionRequest"]!.AsArray();
                    Check(groups.Count == 2 && groups[1]!["hooks"]![0]!["command"]!.GetValue<string>() ==
                        binary + " --ai-hook codex approval", "codex command path");
                }
                else
                {
                    var ag = json["LumaDeck"]!;
                    Check(ag["Stop"]![0]!["command"]!.GetValue<string>() == binary + " --ai-hook antigravity stop", "antigravity stop");
                    foreach (var (key, status) in new[] { ("PreToolUse", "approval"), ("PostToolUse", "clear") })
                    {
                        var matcher = ag[key]![0]!;
                        Check(matcher["matcher"]!.GetValue<string>() == "^ask_question$" &&
                            matcher["hooks"]![0]!["command"]!.GetValue<string>() == binary + " --ai-hook antigravity " + status, "ask_question only");
                    }
                }
                var again = Backup();
                Check(AiReminderHooks.Change(provider, path, bin, true, again).Connected &&
                    !Directory.EnumerateFileSystemEntries(again).Any() && after.SequenceEqual(File.ReadAllBytes(path)), "idempotent connect");
                var undo = Backup();
                var removed = AiReminderHooks.Change(provider, path, bin, false, undo);
                Check(!removed.Connected && removed.CanChange && JsonNode.DeepEquals(Read(), JsonNode.Parse(original)), "other settings retained");
                Check(File.ReadAllBytes(Path.Combine(undo, provider + "-hooks.json")).SequenceEqual(after), "disconnect backup");
                var detached = File.ReadAllBytes(path);
                Check(!AiReminderHooks.Change(provider, path, bin, false, again).Connected &&
                    !Directory.EnumerateFileSystemEntries(again).Any() && detached.SequenceEqual(File.ReadAllBytes(path)), "idempotent disconnect");
            }
            foreach (var bad in new[] { "", "null", "[]", "{", """{"same":1,"same":2}""" })
            {
                File.WriteAllText(path, bad);
                Refused(provider, exe);
            }
            File.WriteAllBytes(path, [0xff, 0xfe, 0x01]);
            Refused(provider, exe);
            File.WriteAllText(path, "{}");
            Refused(provider, Path.Combine(home, "a%PATH%", "LumaDeck.exe"));
        }
        foreach (var bad in new[] { """{"hooks":null}""", """{"hooks":{"PermissionRequest":{}}}""", """{"Hooks":{}}""" })
        {
            File.WriteAllText(path, bad);
            Refused("codex", exe);
        }
        command["timeout"] = 9;
        File.WriteAllText(path, only.ToJsonString());
        Refused("codex", exe);
        File.WriteAllText(path, """{"LumaDeck":{"Stop":[],"custom":"keep"}}""");
        Refused("antigravity", exe);
        File.WriteAllText(path, """{"lumadeck":{}}""");
        Refused("antigravity", exe);
    }
}
