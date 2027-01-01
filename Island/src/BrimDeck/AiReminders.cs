using System.Diagnostics;
using System.IO;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace BrimDeck;

internal sealed record AiCheck(bool Connected, bool CanChange, string Detail, bool Partial = false);
internal sealed record AiSource(string Id, string Name, bool Installed, bool Enabled, bool CanToggle, AiCheck Check, string Status);
internal sealed record AiReport(AiSource[] Sources, string Message, bool HasBackup = false);

internal sealed record AiPaths(string Root, string Home, string Local, string Roaming, string Codex, string Harness, bool Fixture)
{
    internal string Exe => Path.Combine(Root, "LumaDeck.exe");
    internal string Plugin => Path.Combine(Root, "Integrations", "DeepSeekHarness");
    internal string Data => Path.Combine(Root, "LumaDeck.data");
    internal string Backups => Path.Combine(Data, "Backups", "AI");
    internal string Options => Path.Combine(Data, "ai-reminders.json");
    internal string Hooks(string id) => id switch
    {
        "codex" => Path.Combine(Codex, "hooks.json"),
        "antigravity" => Path.Combine(Home, ".gemini", "config", "hooks.json"),
        _ => throw new ArgumentOutOfRangeException(nameof(id))
    };

    internal static AiPaths ForApp(string root, bool fixture)
    {
        string home = fixture ? Path.Combine(root, "LumaDeck.data", "ai-fixture")
            : Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
        string Location(string variable, params string[] parts)
        {
            string? value = fixture ? null : Environment.GetEnvironmentVariable(variable);
            return string.IsNullOrWhiteSpace(value) ? Path.Combine([home, .. parts]) : value;
        }
        return new(root, home, Location("LOCALAPPDATA", "AppData", "Local"), Location("APPDATA", "AppData", "Roaming"),
            Location("CODEX_HOME", ".codex"), Path.Combine(Location("DSH_HOME", ".dsh"), "profiles", "desktop"), fixture);
    }
}

// No write on detection. Existing hooks are discovered by their exact definitions.
// Disabling one source never uninstalls its hook or changes the AI usage settings.
internal sealed class AiReminders(AiPaths paths)
{
    private static readonly object Gate = new();
    private static readonly (string Id, string Name)[] Providers =
        [("codex", "Codex"), ("antigravity", "Antigravity"), ("deepseek", "DeepSeek Harness"), ("gemini", "Gemini")];
    internal string Backups => paths.Backups;

    private sealed class Options(string path)
    {
        private byte[]? _previous = AiFiles.Read(path);
        private JsonObject _doc = new();
        private readonly Dictionary<string, HashSet<string>> _values = [];
        internal void Load()
        {
            if (_previous != null)
            {
                if (_previous.Length > 65536) throw new InvalidDataException();
                ReadOnlySpan<byte> bytes = _previous;
                if (bytes.StartsWith(Encoding.UTF8.Preamble)) bytes = bytes[3..];
                _doc = JsonNode.Parse(bytes, documentOptions: new JsonDocumentOptions { AllowDuplicateProperties = false })?.AsObject()
                    ?? throw new InvalidDataException();
            }
            foreach (var key in new[] { "disabled", "disconnected" })
            {
                _values[key] = [];
                if (!_doc.TryGetPropertyValue(key, out var array)) continue;
                if (array is not JsonArray entries) throw new InvalidDataException();
                foreach (var value in entries) _values[key].Add(value?.GetValue<string>() ?? throw new InvalidDataException());
            }
        }

        internal bool Has(string key, string id) => _values[key].Contains(id);
        internal void Set(string key, string id, bool value, string backup)
        {
            if (Has(key, id) == value) return;
            var ids = _values[key];
            if (value) ids.Add(id); else ids.Remove(id);
            _doc[key] = new JsonArray(ids.Order(StringComparer.Ordinal).Select(i => (JsonNode?)JsonValue.Create(i)).ToArray());
            byte[] next = Encoding.UTF8.GetBytes(_doc.ToJsonString());
            if (next.Length > 65536) throw new InvalidDataException();
            AiFiles.Replace(path, _previous, next, backup, "ai-reminders.json");
            _previous = next;
        }
    }

    private bool Running(string name)
    {
        if (paths.Fixture) return false;
        var processes = Process.GetProcessesByName(name);
        foreach (var p in processes) p.Dispose();
        return processes.Length > 0;
    }

    private static bool Exists(string path)
    {
        AiFiles.CheckPath(path);
        return File.Exists(path);
    }

    private bool Installed(string id)
    {
        if (id == "gemini")
        {
            string dir = Path.Combine(paths.Local, "Google", "Gemini");
            AiFiles.CheckPath(dir);
            return Directory.Exists(dir) && Directory.EnumerateDirectories(dir, "app-*").Any(sub =>
                Path.GetFileName(sub).Length > 4 && Path.GetFileName(sub)[4..].All(c => char.IsAsciiDigit(c) || c == '.') &&
                Exists(Path.Combine(sub, "Gemini.exe")));
        }
        if (id == "codex")
            return Running("Codex") || Exists(Path.Combine(paths.Codex, "thread_history_1.sqlite")) ||
                Exists(Path.Combine(paths.Roaming, "npm", "codex.cmd")) || File.Exists(Path.Combine(paths.Local, "Microsoft", "WindowsApps", "codex.exe"));
        return Running("Antigravity") || Running("agy") || Exists(Path.Combine(paths.Home, ".local", "bin", "agy.exe")) ||
            Exists(Path.Combine(paths.Local, "Programs", "Antigravity", "Antigravity.exe")) ||
            Exists(Path.Combine(paths.Local, "agy", "bin", "agy.exe")) ||
            Exists(Path.Combine(paths.Home, ".gemini", "antigravity", "bin", "agy.exe")) ||
            Exists(Path.Combine(paths.Home, ".gemini", "antigravity", "settings.json"));
    }

    private AiSource Scan((string Id, string Name) provider, Options options, string? harness)
    {
        var (id, name) = provider;
        bool detached = options.Has("disconnected", id), muted = options.Has("disabled", id);
        try
        {
            bool installed = id == "deepseek" ? harness != null : Installed(id);
            AiCheck check = id switch
            {
                "deepseek" => AiHarness.Inspect(harness, paths.Harness, paths.Plugin),
                "gemini" => new(installed && !detached, installed, installed
                    ? "仅识别 Windows 桌面版的任务按钮，部分状态可能无法识别。" : "未检测到 Gemini 桌面版，网页版不支持。"),
                _ => AiReminderHooks.Inspect(id, paths.Hooks(id), paths.Exe)
            };
            if (!installed && !check.Connected && !check.Partial && check.CanChange)
                check = new(false, false, "未检测到客户端，请启动后刷新检测。");
            if (detached && check.Connected)
                check = check with { Connected = false, Detail = "本机已解除提醒，接入后将恢复。" };
            bool native = id == "codex" && !detached && Exists(Path.Combine(paths.Codex, "thread_history_1.sqlite"));
            string status = check.Connected ? "已接入" : detached ? "已解除" : native ? "仅任务状态" :
                check.Partial ? "需检查" : !installed ? "未检测到" : check.CanChange ? "待接入" : "待处理";
            bool enabled = !muted && !detached;
            if (!enabled && !detached && (installed || check.Connected)) status += " · 已暂停";
            return new(id, name, installed, enabled, !detached && (native || check.Connected), check, status);
        }
        catch { return new(id, name, false, false, false, new(false, false, "无法安全检测，请检查本地路径和文件权限。"), "需检查"); }
    }

    private string BackupDir() => Path.Combine(paths.Backups, DateTime.Now.ToString("yyyyMMdd-HHmmss") + "-" + Guid.NewGuid().ToString("N")[..8]);

    internal AiReport Inspect() => Execute(null, null, null);
    internal AiReport Toggle(string source, bool enabled) => Execute(source, null, enabled);
    internal AiReport Connect(string source, bool connected) => Execute(source, connected, null);

    private AiReport Execute(string? source, bool? connect, bool? enabled)
    {
        lock (Gate)
        {
            try
            {
                var options = new Options(paths.Options);
                options.Load();
                string? harness = paths.Fixture ? null : AiHarness.Locate();
                AiSource[] ReadAll() => Providers.Select(p => Scan(p, options, harness)).ToArray();
                var rows = ReadAll();
                var messages = new List<string>();
                foreach (var row in rows)
                {
                    if (source != row.Id && source != "all") continue;
                    var id = row.Id;
                    string backup = BackupDir();
                    if (enabled != null)
                    {
                        if (!row.CanToggle) continue;
                        options.Set("disabled", id, !enabled.Value, backup);
                        messages.Add(row.Name + (enabled.Value ? " 提醒已开启。" : " 提醒已暂停，接入配置已保留。"));
                        continue;
                    }
                    if (connect is not bool add || (source == "all" && (!add || row.Check.Connected || !row.Check.CanChange))) continue;
                    if (!row.Check.CanChange || row.Check.Connected == add)
                    {
                        messages.Add(row.Name + " · " + row.Check.Detail);
                        continue;
                    }
                    AiCheck result = id switch
                    {
                        "codex" or "antigravity" => AiReminderHooks.Change(id, paths.Hooks(id), paths.Exe, add, backup),
                        "deepseek" when !paths.Fixture => AiHarness.Change(harness, paths.Harness, paths.Plugin, add, backup),
                        "gemini" => new(add, true, "桌面状态检测"),
                        _ => new(false, false, "客户端不可用。", true)
                    };
                    if (result.Partial || result.Connected != add)
                    {
                        messages.Add(row.Name + " · " + result.Detail);
                        continue;
                    }
                    options.Set("disconnected", id, !add, backup);
                    messages.Add(row.Name + (add ? " 已接入" + (options.Has("disabled", id) ? "，仍为暂停状态。" : "。") : " 已解除接入。"));
                }
                if (source != null) rows = ReadAll();
                return new(rows, string.Join(" ", messages), Directory.Exists(paths.Backups));
            }
            catch
            {
                return new([], "操作未完成，请检查本地设置和备份目录后刷新检测。", Directory.Exists(paths.Backups));
            }
        }
    }

    internal static ProcessStartInfo Preview(string exe, string source, string status)
    {
        if (!Providers.Any(p => p.Id == source) || status is not ("completed" or "approval" or "failed"))
            throw new ArgumentException();
        return new(exe) { UseShellExecute = false, CreateNoWindow = true, WorkingDirectory = Path.GetDirectoryName(exe)!,
            ArgumentList = { "--ai-test", source, status } };
    }

    internal string Test(string source, string status)
    {
        try
        {
            using var test = Process.Start(Preview(paths.Exe, source, status));
            if (test != null && test.WaitForExit(5000) && test.ExitCode == 0)
                return "已发送测试提醒。测试只检查胶囊显示，不能确认客户端授权。";
        }
        catch { }
        return "测试未送达，请确认 LumaDeck 正在运行。";
    }
}
