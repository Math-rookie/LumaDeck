using System.IO;
using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace BrimDeck;

/// User-level hook definitions only. This never opens a session, launches
/// a client or changes trust, authorization or execution policy.
internal static class AiReminderHooks
{
    private sealed class Conflict : Exception { }
    private static readonly UTF8Encoding Utf8 = new(false, true);
    private static readonly JsonSerializerOptions Output = new() { WriteIndented = true, Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping };

    internal static AiCheck Inspect(string provider, string path, string exe)
        => Apply(provider, path, exe, null, null);

    internal static AiCheck Change(string provider, string path, string exe, bool connect, string backupDir)
        => Apply(provider, path, exe, connect, backupDir);

    private static AiCheck Apply(string provider, string path, string exe, bool? requested, string? backupDir)
    {
        if (provider is not ("codex" or "antigravity"))
            return new(false, false, "不支持此回调来源");
        try
        {
            // Both clients may use a shell. Refuse substitutions and ambiguous
            // commands rather than interpolating an unsafe installation path.
            if (!Path.IsPathFullyQualified(exe) || !Path.IsPathFullyQualified(path) ||
                !Path.GetFileName(exe).Equals("LumaDeck.exe", StringComparison.OrdinalIgnoreCase) ||
                exe.Length < 4 || !char.IsAsciiLetter(exe[0]) || exe[1] != ':' ||
                exe.Any(c => char.IsControl(c) || "\"%$!&|;<>^\u0060'*?".Contains(c)) ||
                !string.Equals(Path.GetFullPath(exe), exe, StringComparison.OrdinalIgnoreCase))
                return new(false, false, "安装路径不适合写入回调，请检查路径");

            var previous = AiFiles.Read(path);
            bool bom = previous.AsSpan().StartsWith(Encoding.UTF8.Preamble);
            var root = new JsonObject();
            if (previous != null)
            {
                var bytes = previous.AsSpan(bom ? Encoding.UTF8.Preamble.Length : 0);
                _ = Utf8.GetCharCount(bytes);
                root = JsonNode.Parse(bytes, documentOptions: new JsonDocumentOptions { AllowDuplicateProperties = false })
                    as JsonObject ?? throw new JsonException();
            }

            bool connected = provider == "codex"
                ? Codex(root, exe, requested)
                : Antigravity(root, exe, requested);
            if (requested is bool target && target != connected)
            {
                byte[] next = Utf8.GetBytes(root.ToJsonString(Output) + Environment.NewLine);
                if (bom) next = [.. Encoding.UTF8.Preamble, .. next];
                AiFiles.Replace(path, previous, next, backupDir!, provider + "-hooks.json");
                connected = target;
            }
            return new(connected, true, (provider, connected) switch
            {
                ("codex", true) => "已配置权限回调，请在 Codex 的 /hooks 中核对并信任",
                ("codex", false) => "接入后需在 Codex 的 /hooks 中手动信任权限回调",
                (_, true) => "已配置任务结束和提问回调，部分权限弹窗不会触发提醒",
                _ => "可接入任务结束和提问回调"
            });
        }
        catch (Conflict)
        {
            return new(false, false, "已有同名或自定义回调，请检查 hooks.json，未做修改", true);
        }
        catch (Exception e) when (e is JsonException or ArgumentException or InvalidOperationException or NotSupportedException)
        {
            return new(false, false, "hooks.json 格式或编码不兼容，请手动检查", true);
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException or System.Security.SecurityException)
        {
            return new(false, false, "无法安全读取、备份或更新回调，请检查权限后刷新", true);
        }
    }

    private static T? Field<T>(JsonObject parent, string key) where T : JsonNode
    {
        if (parent.Any(p => p.Key != key && p.Key.Equals(key, StringComparison.OrdinalIgnoreCase)))
            throw new Conflict();
        return parent.TryGetPropertyValue(key, out var value) ? value as T ?? throw new JsonException() : null;
    }

    private static string Binary(string exe) => exe.IndexOfAny([' ', '(', ')']) < 0 ? exe : $"\"{exe}\"";

    private static JsonObject Command(string binary, string args) => new()
    {
        ["type"] = "command", ["command"] = $"{binary} --ai-hook {args}", ["timeout"] = 3
    };

    private static bool TargetsLuma(JsonObject hook)
    {
        // Inspect only command slots. Never evaluate commands or examine a
        // prompt, arbitrary arguments or other user-defined content.
        foreach (var (key, node) in hook)
        {
            if (key is not ("command" or "commandWindows" or "command_windows")) continue;
            if (node is not JsonValue value || !value.TryGetValue<string>(out var text)) throw new JsonException();
            if (text.Contains("LumaDeck.exe", StringComparison.OrdinalIgnoreCase) &&
                text.Contains("--ai-hook", StringComparison.OrdinalIgnoreCase)) return true;
        }
        return false;
    }

    // Return the state before the requested edit. Preserve adjacent handlers.
    // A custom matcher, changed arguments or extra options make a hook user-owned.
    private static bool Codex(JsonObject root, string exe, bool? requested)
    {
        var hooks = Field<JsonObject>(root, "hooks");
        var groups = hooks == null ? null : Field<JsonArray>(hooks, "PermissionRequest");
        const string args = "codex approval";
        var expected = Command(Binary(exe), args);
        JsonObject? owned = null;
        if (groups != null)
        {
            foreach (var entry in groups)
            {
                var group = entry as JsonObject ?? throw new JsonException();
                var list = Field<JsonArray>(group, "hooks") ?? throw new JsonException();
                foreach (var item in list)
                {
                    var hook = item as JsonObject ?? throw new JsonException();
                    if (!TargetsLuma(hook)) continue;
                    if (owned != null || group.Count != 1 ||
                        (!JsonNode.DeepEquals(hook, expected) && !JsonNode.DeepEquals(hook, Command($"\"{exe}\"", args))))
                        throw new Conflict();
                    owned = hook;
                }
            }
        }
        if (requested == true && owned == null)
        {
            if (hooks == null) root["hooks"] = hooks = new JsonObject();
            if (groups == null) hooks["PermissionRequest"] = groups = new JsonArray();
            groups.Add(new JsonObject { ["hooks"] = new JsonArray(expected) });
        }
        else if (requested == false && owned != null)
        {
            var list = (JsonArray)owned.Parent!;
            list.Remove(owned);
            if (list.Count == 0) groups!.Remove(list.Parent);
            if (groups!.Count == 0) hooks!.Remove("PermissionRequest");
            if (hooks!.Count == 0) root.Remove("hooks");
        }
        return owned != null;
    }

    private static JsonObject GravityDefinition(string binary)
    {
        JsonObject Match(string action) => new()
        {
            ["matcher"] = "^ask_question$",
            ["hooks"] = new JsonArray(Command(binary, "antigravity " + action))
        };
        return new()
        {
            ["PreToolUse"] = new JsonArray(Match("approval")),
            ["PostToolUse"] = new JsonArray(Match("clear")),
            ["Stop"] = new JsonArray(Command(binary, "antigravity stop"))
        };
    }

    private static bool Antigravity(JsonObject root, string exe, bool? requested)
    {
        var owned = Field<JsonObject>(root, "LumaDeck");
        var expected = GravityDefinition(Binary(exe));
        if (owned != null && !JsonNode.DeepEquals(owned, expected) &&
            !JsonNode.DeepEquals(owned, GravityDefinition($"\"{exe}\""))) throw new Conflict();
        if (requested == true && owned == null) root["LumaDeck"] = expected;
        else if (requested == false && owned != null) root.Remove("LumaDeck");
        return owned != null;
    }
}
