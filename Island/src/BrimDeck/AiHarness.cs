using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;
using Microsoft.Win32;

namespace BrimDeck;

// The desktop profile belongs to Harness. Only its bundled CLI can change it.
// Detection never loads a profile, launches the CLI, or inspects sessions.
internal static class AiHarness
{
    private const string Client = "DeepSeek Harness";
    private const string Publisher = "Hangzhou DeepSeek Artificial Intelligence Co., Ltd.";
    private const string Package = "dsh-plugin-lumadeck";
    private const string Entry = @"dsh\node_modules\@deepseek-ai\dsh-desktop-host\lib\cli.js";
    private static readonly string[] ConfigFiles = ["package.json", "pnpm-lock.yaml", "pnpm-workspace.yaml", "cordis.yml", "cordis.patch.yml", "compatibility.json"];
    private static readonly StringComparer Paths = StringComparer.OrdinalIgnoreCase;
    private sealed record ClientStamp(string Path, long Size, long Written);
    private static volatile ClientStamp? _last;

    internal static string? Locate()
    {
        // Start with the running instance. A portable build may differ from the
        // registered one. Keep that choice after the user has quit the client.
        var candidates = new List<string?>();
        foreach (var process in Process.GetProcessesByName(Client))
        {
            using (process)
                try { candidates.Add(process.MainModule?.FileName); } catch { }
        }
        candidates.Add(_last?.Path);
        foreach (var hive in new[] { Registry.CurrentUser, Registry.LocalMachine })
        {
            try
            {
                using var apps = hive.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Uninstall");
                if (apps == null) continue;
                foreach (string name in apps.GetSubKeyNames())
                {
                    using var app = apps.OpenSubKey(name);
                    if (app?.GetValue("DisplayName") is not string display ||
                        !(display == Client || display.StartsWith(Client + " ", StringComparison.Ordinal))) continue;
                    if (app.GetValue("InstallLocation") is string dir)
                        candidates.Add(Path.Combine(dir.Trim('"'), Client + ".exe"));
                    if (app.GetValue("DisplayIcon") is string icon)
                        candidates.Add(icon.Split(",0")[0].Trim('"'));
                }
            }
            catch { /* Missing or inaccessible entries do not prevent local discovery. */ }
        }
        candidates.Add(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Programs", Client, Client + ".exe"));
        candidates.Add(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles), Client, Client + ".exe"));
        foreach (var path in candidates.Where(s => s != null).Distinct(Paths))
        {
            try
            {
                if (path is null || !Paths.Equals(Path.GetFileName(path), Client + ".exe")) continue;
                AiFiles.CheckPath(path);
                var exe = new FileInfo(path);
                var stamp = new ClientStamp(exe.FullName, exe.Length, exe.LastWriteTimeUtc.Ticks);
                if (_last == stamp) return stamp.Path;
                using var file = exe.OpenRead();
                if (!Official(file)) continue;
                _last = stamp;
                return stamp.Path;
            }
            catch { }
        }
        return null;
    }

    private static bool Official(FileStream exe) =>
        Paths.Equals(Path.GetFileName(exe.Name), Client + ".exe") &&
        FileVersionInfo.GetVersionInfo(exe.Name).ProductName == Client &&
        Native.GoogleCliSignature.Verify(exe, Publisher);

    private static bool Running()
    {
        var processes = Process.GetProcessesByName(Client);
        foreach (var p in processes) p.Dispose();
        return processes.Length > 0;
    }

    // Match only a local link owned by this installation, never a package from
    // the registry with the same name or a link to another copy of LumaDeck.
    private static bool PointsHere(string path, string profile, string plugin)
    {
        if (path.StartsWith(@"\\?\", StringComparison.Ordinal) || path.StartsWith(@"\??\", StringComparison.Ordinal)) path = path[4..];
        return Paths.Equals(Path.TrimEndingDirectorySeparator(Path.GetFullPath(path, profile)), Path.TrimEndingDirectorySeparator(Path.GetFullPath(plugin)));
    }

    private static JsonObject Parse(byte[] bytes)
    {
        ReadOnlySpan<byte> json = bytes;
        if (json.StartsWith(Encoding.UTF8.Preamble)) json = json[3..];
        return JsonNode.Parse(json, documentOptions: new JsonDocumentOptions { AllowDuplicateProperties = false })?.AsObject() ?? throw new InvalidDataException();
    }

    internal static AiCheck Profile(byte[]? bytes, string profile, string plugin)
    {
        if (bytes is null) return new(false, false, "先打开一次客户端以初始化桌面配置。");
        try
        {
            var data = Parse(bytes);
            var bundles = data["dsh"]?["profile"]?["bundles"]?.AsArray();
            if (bundles == null) return new(false, false, "无法识别桌面插件配置。");
            bool active = bundles.Any(b => b is JsonValue value && value.TryGetValue<string>(out var id) && id == Package);
            var dependencies = data["dependencies"]?.AsObject();
            if (dependencies?.ContainsKey(Package) == true)
            {
                string spec = dependencies[Package]?.GetValue<string>() ?? "";
                if (!(spec.StartsWith("link:", StringComparison.Ordinal) || spec.StartsWith("file:", StringComparison.Ordinal))
                    || spec.Length <= 5 || !PointsHere(spec[5..], profile, plugin))
                    return new(false, false, "同名插件来自其他位置，已保留原配置。");
            }
            else if (active) return new(false, false, "同名插件的来源不明确，请在客户端检查。");
            else return new(false, true, "可安装随附的本地插件。");
            return active ? new(true, true, "本地插件已启用。") : new(false, true, "插件已登记，尚未启用。", true);
        }
        catch { return new(false, false, "无法读取桌面插件配置，未修改文件。"); }
    }

    internal static AiCheck Inspect(string? appExe, string profileDir, string pluginDir)
    {
        if (appExe == null) return new(false, false, "未检测到受支持的桌面客户端。");
        try
        {
            var check = Profile(AiFiles.Read(Path.Combine(profileDir, "package.json")), profileDir, pluginDir);
            if (!check.CanChange) return check;
            if (!Directory.Exists(pluginDir) || !PluginIntact(pluginDir))
                return new(false, false, "随附插件缺失或已变更，请修复 LumaDeck 安装。");
            if (!File.Exists(Path.Combine(Path.GetDirectoryName(appExe)!, "resources", "runtime", "cli", "bin", "dsh.cmd")))
                return check with { CanChange = false, Detail = "客户端未提供桌面插件管理工具。" };
            // pnpm may leave a harmless link after removal. Do not delete it.
            string modules = Path.Combine(profileDir, "node_modules");
            AiFiles.CheckPath(modules);
            string link = Path.Combine(modules, Package);
            string? target = null;
            try { target = new DirectoryInfo(link).LinkTarget; }
            catch (FileNotFoundException) { }
            catch (DirectoryNotFoundException) { }
            if (target != null ? !PointsHere(target, modules, pluginDir) : Directory.Exists(link) || File.Exists(link))
                return new(false, false, "同名插件链接指向其他位置，已保留原配置。");
            // The canonical plugin and its entry have already passed PluginIntact.
            // Compare the link itself to that verified directory, without following
            // a second path through the client's node_modules tree.
            if (check.Connected && target == null)
                check = new(false, true, "本地插件链接缺失。", true);
            if (Running())
                return check with { CanChange = false, Detail = check.Connected
                    ? "插件已启用。解除接入前需先完全退出客户端。"
                    : (check.Partial ? check.Detail : "") + "请先从托盘完全退出客户端，再刷新接入。" };
            return check;
        }
        catch { return new(false, false, "插件配置不可用，请检查客户端。"); }
    }

    // Ship only the three audited local package files. Ignore checkout line endings.
    private static bool PluginIntact(string dir)
    {
        bool Matches(string name, string hash)
        {
            var bytes = AiFiles.Read(Path.Combine(dir, name));
            if (bytes == null || bytes.Length > 65536) return false;
            var text = Encoding.UTF8.GetString(bytes).Replace("\r\n", "\n");
            return Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(text))) == hash;
        }
        return Matches("package.json", "E62E16BC2412146E7243FAAF851FD7CD06A2CC6BEB15F5F347EB9B77D71D9EF1")
            && Matches("index.js", "B17A1C3DC9C8C6A842D7CE8A07858C4B8DC8C2DAA4FF8BE0143B4AD122DA26CC")
            && Matches("cordis.patch.yml", "4908E800CD1BC1E7DEAAFA8BE0E60F4D2D3CC93E7A49169F8793545CF5419D66");
    }

    internal static AiCheck Change(string? appExe, string profileDir, string pluginDir, bool connect, string backupDir)
    {
        var before = Inspect(appExe, profileDir, pluginDir);
        if (appExe is null || !before.CanChange) return before with { Partial = true };
        if (before.Connected == connect && !before.Partial) return before;
        try
        {
            string archive = Path.Combine(Path.GetDirectoryName(appExe)!, "resources", "app.asar");
            AiFiles.CheckPath(appExe);
            AiFiles.CheckPath(archive);
            using var app = File.OpenRead(appExe);
            using var pack = File.OpenRead(archive);
            if (!Official(app) || !SignedCli(appExe, pack))
                return before with { CanChange = false, Partial = true, Detail = "客户端或内置管理工具校验失败，未执行。" };
            var files = ConfigFiles.ToDictionary(name => name, name => AiFiles.Read(Path.Combine(profileDir, name)));
            foreach (var (name, data) in files)
                AiFiles.Backup(Path.Combine(profileDir, name), data, backupDir, "harness-" + name);
            var current = Inspect(appExe, profileDir, pluginDir);
            if (current != before || files.Any(kv => !Same(kv.Value, AiFiles.Read(Path.Combine(profileDir, kv.Key)))))
                return current with { Partial = true, Detail = "客户端状态或配置已变化，请刷新后重试。" };
            var info = Command(appExe, profileDir, pluginDir, connect);
            if (Running()) return before with { CanChange = false, Partial = true, Detail = "请先完全退出客户端。" };
            using var cli = Process.Start(info) ?? throw new InvalidOperationException();
            cli.StandardInput.Close();
            // Never keep or display command output (it can contain local paths).
            _ = cli.StandardOutput.BaseStream.CopyToAsync(Stream.Null);
            _ = cli.StandardError.BaseStream.CopyToAsync(Stream.Null);
            if (!cli.WaitForExit(90000))
                return before with { CanChange = false, Partial = true, Detail = "客户端仍在处理，请稍后刷新。原配置已备份。" };
            var result = Inspect(appExe, profileDir, pluginDir);
            var updated = AiFiles.Read(Path.Combine(profileDir, "package.json"));
            if (cli.ExitCode != 0 || result.Connected != connect || result.Partial || !result.CanChange ||
                !UnrelatedPreserved(files["package.json"], updated) ||
                files.Any(kv => kv.Key is not ("package.json" or "pnpm-lock.yaml") && !Same(kv.Value, AiFiles.Read(Path.Combine(profileDir, kv.Key)))))
                return result with { Partial = true, Detail = "插件变更未通过核对，已保留原配置备份。请检查客户端。" };
            return result with { Detail = connect ? "已离线接入，下次启动客户端时生效。" : "已解除本地插件，原有配置已备份。" };
        }
        catch { return before with { Partial = true, Detail = "未完成插件变更，请检查客户端、配置和备份目录。" }; }
    }

    private static bool Same(byte[]? a, byte[]? b) => a == null ? b == null : b != null && a.AsSpan().SequenceEqual(b);

    internal static bool UnrelatedPreserved(byte[]? before, byte[]? after)
    {
        if (before == null || after == null) return false;
        static JsonObject WithoutPlugin(byte[] contents)
        {
            var manifest = Parse(contents);
            var dependencies = manifest["dependencies"]?.AsObject();
            dependencies?.Remove(Package);
            if (dependencies?.Count == 0) manifest.Remove("dependencies");
            var bundles = manifest["dsh"]!["profile"]!["bundles"]!.AsArray();
            for (int i = bundles.Count - 1; i >= 0; i--)
                if (bundles[i] is JsonValue item && item.TryGetValue<string>(out string? id) && id == Package)
                    bundles.RemoveAt(i);
            return manifest;
        }
        var old = WithoutPlugin(before);
        var next = WithoutPlugin(after);
        // pnpm may record its own version on the first installation.
        if (!old.ContainsKey("packageManager")) next.Remove("packageManager");
        return JsonNode.DeepEquals(old, next);
    }

    internal static ProcessStartInfo Command(string appExe, string profileDir, string pluginDir, bool connect)
    {
        var profile = new DirectoryInfo(profileDir);
        if (profile.Name != "desktop" || profile.Parent?.Name != "profiles" || profile.Parent.Parent == null)
            throw new InvalidDataException();
        // Equivalent to the shipped dsh.cmd. No shell, PATH lookup of dsh, or
        // user-controlled command string. Forward no Node preload or AI keys.
        var info = new ProcessStartInfo(appExe)
        {
            WorkingDirectory = Path.GetDirectoryName(appExe)!,
            UseShellExecute = false, CreateNoWindow = true,
            RedirectStandardError = true, RedirectStandardOutput = true, RedirectStandardInput = true
        };
        info.Environment.Clear();
        foreach (var name in new[] { "SystemRoot", "WINDIR", "TEMP", "TMP", "APPDATA", "LOCALAPPDATA", "USERPROFILE", "HOME", "PATH", "COMSPEC", "PATHEXT", "PROGRAMDATA", "ProgramFiles" })
            if (Environment.GetEnvironmentVariable(name) is string value) info.Environment[name] = value;
        info.Environment["ELECTRON_RUN_AS_NODE"] = "1";
        info.Environment["DSH_HOME"] = profile.Parent.Parent.FullName;
        info.Environment["npm_config_offline"] = "true";
        info.Environment["npm_config_ignore_scripts"] = "true";
        info.ArgumentList.Add("--expose-internals");
        info.ArgumentList.Add(Path.Combine(info.WorkingDirectory, "resources", "app.asar", Entry));
        foreach (var arg in new[] { "plugin", "--profile", "desktop", connect ? "add" : "remove", connect ? pluginDir : Package,
                     connect ? "--offline" : "--config.offline=true", connect ? "--ignore-scripts" : "--config.ignore-scripts=true" })
            info.ArgumentList.Add(arg);
        return info;
    }

    // Read the Electron integrity resource as data only. It binds the installed
    // archive header (including the CLI entry hash) to the signed executable.
    private static bool SignedCli(string exe, FileStream pack)
    {
        nint image = LoadLibraryExW(exe, 0, 0x22 /* AS_DATAFILE | AS_IMAGE_RESOURCE */);
        if (image == 0) return false;
        try
        {
            nint resource = FindResourceW(image, "ELECTRONASAR", "INTEGRITY");
            if (resource == 0) return false;
            int length = SizeofResource(image, resource);
            nint data = LockResource(LoadResource(image, resource));
            if (data == 0 || length is <= 0 or > 32768) return false;
            var payload = new byte[length];
            Marshal.Copy(data, payload, 0, length);
            using var table = JsonDocument.Parse(payload);
            var record = table.RootElement.EnumerateArray().Single(r =>
                r.GetProperty("file").GetString()?.Replace('/', '\\') == @"resources\app.asar" && r.GetProperty("alg").GetString() == "SHA256");
            return CliHeader(pack, record.GetProperty("value").GetString());
        }
        finally { FreeLibrary(image); }
    }

    internal static bool CliHeader(Stream pack, string? expected)
    {
        using var reader = new BinaryReader(pack, Encoding.UTF8, leaveOpen: true);
        if (reader.ReadInt32() != 4) return false;
        int size = reader.ReadInt32();
        if (size is <= 8 or > 32 * 1024 * 1024 || reader.ReadInt32() != size - 4) return false;
        int length = reader.ReadInt32();
        if (length <= 0 || length > size - 8) return false;
        byte[] header = reader.ReadBytes(length);
        if (header.Length != length || !StringComparer.OrdinalIgnoreCase.Equals(Convert.ToHexString(SHA256.HashData(header)), expected)) return false;
        using var doc = JsonDocument.Parse(header);
        var entry = doc.RootElement;
        foreach (string name in Entry.Split('\\'))
            if (!entry.TryGetProperty("files", out var children) || !children.TryGetProperty(name, out entry)) return false;
        if (entry.TryGetProperty("unpacked", out _) || !long.TryParse(entry.GetProperty("offset").GetString(), out var offset) || offset < 0) return false;
        var integrity = entry.GetProperty("integrity");
        int bytes = entry.GetProperty("size").GetInt32();
        if (bytes is <= 0 or > 4 * 1024 * 1024 || integrity.GetProperty("algorithm").GetString() != "SHA256" || offset > pack.Length - 8 - size - bytes) return false;
        pack.Position = 8L + size + offset;
        var content = reader.ReadBytes(bytes);
        return content.Length == bytes && StringComparer.OrdinalIgnoreCase.Equals(Convert.ToHexString(SHA256.HashData(content)), integrity.GetProperty("hash").GetString());
    }

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern nint LoadLibraryExW(string name, nint file, uint flags);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern nint FindResourceW(nint image, string name, string type);
    [DllImport("kernel32.dll")] private static extern nint LoadResource(nint image, nint resource);
    [DllImport("kernel32.dll")] private static extern int SizeofResource(nint image, nint resource);
    [DllImport("kernel32.dll")] private static extern nint LockResource(nint resource);
    [DllImport("kernel32.dll")] private static extern bool FreeLibrary(nint image);
}
