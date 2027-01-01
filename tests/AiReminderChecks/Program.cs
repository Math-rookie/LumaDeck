using BrimDeck;

if (args is ["--detect-only", var installed])
{
    var read = new AiReminders(AiPaths.ForApp(Path.GetFullPath(installed), false)).Inspect();
    foreach (var item in read.Sources)
        Console.WriteLine($"{item.Id} detected={item.Installed} connected={item.Check.Connected} enabled={item.Enabled} change={item.Check.CanChange} partial={item.Check.Partial}");
    return read.Sources.Length == 4 ? 0 : 1;
}

static void Check(bool ok, string name)
{
    if (!ok) throw new InvalidOperationException(name);
}
static void Seed(string path, string contents)
{
    Directory.CreateDirectory(Path.GetDirectoryName(path)!);
    File.WriteAllText(path, contents);
}
var root = Directory.CreateTempSubdirectory("lumadeck-ai-").FullName;
try
{
    HookChecks.Run(root);
    HarnessChecks.Run(root);
    Console.WriteLine("PASS: synthetic hook merge, backup, removal and Harness ownership/CLI checks");
    var paths = AiPaths.ForApp(Path.Combine(root, "Demo"), true);
    var service = new AiReminders(paths);
    var absent = service.Inspect().Sources;
    Check(absent.Length == 4 && !absent.Any(s => s.Check.CanChange || s.Installed) && !Directory.Exists(paths.Root), "read-only missing clients");
    Seed(Path.Combine(paths.Codex, "thread_history_1.sqlite"), "unread");
    Seed(Path.Combine(paths.Home, ".local", "bin", "agy.exe"), "inert");
    Seed(Path.Combine(paths.Local, "Google", "Gemini", "app-1.2.3", "Gemini.exe"), "inert");
    const string original = "{\"unrelated\":true}";
    Seed(paths.Hooks("codex"), original);
    Seed(paths.Options, "{\"other\":17,\"disconnected\":[\"gemini\"]}");
    var initial = service.Inspect().Sources;
    Check(initial.Count(s => s.Installed) == 3 && !initial.Any(s => s.Check.Connected) && !Directory.Exists(paths.Backups), "detection");
    var connected = service.Connect("all", true);
    Check(connected.Sources.Count(s => s.Check.Connected) == 3, "connect-all");
    Check(Directory.GetFiles(paths.Backups, "codex-hooks.json", SearchOption.AllDirectories).Any(p => File.ReadAllText(p) == original), "exact backup");
    Check(Directory.GetFiles(paths.Backups, "antigravity-hooks.json.absent", SearchOption.AllDirectories).Length == 1, "missing file recorded");
    string saved = File.ReadAllText(paths.Hooks("codex"));
    var muted = service.Toggle("codex", false);
    Check(muted.Sources.Single(s => !s.Enabled).Id == "codex" && File.ReadAllText(paths.Hooks("codex")) == saved, "independent pause");
    foreach (var id in new[] { "codex", "antigravity", "gemini" })
    {
        var disconnected = service.Connect(id, false).Sources.Single(s => s.Id == id);
        Check(!disconnected.Check.Connected && !disconnected.Enabled, "disconnect " + id);
        var restored = new AiReminders(paths).Connect(id, true).Sources.Single(s => s.Id == id);
        Check(restored.Check.Connected && restored.Enabled == (id != "codex"), "persist " + id);
    }
    Check(service.Toggle("codex", true).Sources.All(s => s.Enabled) && File.ReadAllText(paths.Options).Contains("\"other\":17"), "preserve preferences");
    var command = AiReminders.Preview(paths.Exe, "deepseek", "approval");
    Check(!command.UseShellExecute && command.ArgumentList.SequenceEqual(["--ai-test","deepseek","approval"]), "test protocol");
    try { AiReminders.Preview(paths.Exe, "codex", "clear"); throw new InvalidOperationException(); } catch (ArgumentException) { }
    var previous = File.ReadAllBytes(paths.Options);
    Seed(paths.Options, "{");
    try { AiFiles.Replace(paths.Options, previous, [], paths.Backups, "race"); throw new InvalidOperationException(); } catch (IOException) { }
    Check(service.Toggle("codex", false).Sources.Length == 0 && File.ReadAllText(paths.Options) == "{", "invalid state preserved");
    Console.WriteLine("PASS: read-only scan, one-click setup, independent switches, restore, restart, enum test, concurrent edits");
    return 0;
}
finally { Directory.Delete(root, true); }
