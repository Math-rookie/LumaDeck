using System.Diagnostics;
using System.IO;
using System.Net.Http;
using System.Security.Cryptography;
using System.Text.Json;

namespace BrimDeck;

/// Runs on the settings dispatcher. Network and file operations yield to the UI.
/// Only an explicit confirmation in the settings UI calls InstallAsync.
internal sealed class UpdateManager : IDisposable
{
    private sealed record Options(bool AutoCheck, bool AutoDownload, DateTimeOffset LastAttempt);
    private readonly string directory;
    private string Preferences => Path.Combine(directory, "preferences.json");
    private string Manifest => Path.Combine(directory, "pending.json");
    private string Installer => Path.Combine(directory, "LumaDeck-Setup.exe");
    private readonly Version current;
    private readonly HttpClient http;
    private readonly UpdateFeed feed;
    private readonly Func<string, Process> launch;
    private readonly Action<UpdateManager> notify;
    private readonly CancellationTokenSource lifetime = new();
    private CancellationTokenSource? operation;
    private Options options = new(true, true, default);
    private UpdateRelease? release;
    private bool background, downloading, installing, disposed, restored;
    private Version? notified;

    internal string CurrentVersion => current.ToString();
    internal string Status { get; private set; } = "每天自动检查一次，安装前会请你确认";
    internal string? NewVersion => release?.Version.ToString();
    internal bool AutoCheck => options.AutoCheck;
    internal bool AutoDownload => options.AutoDownload;
    internal bool Busy => operation != null;
    internal bool Ready { get; private set; }
    internal event Action? Changed;

    internal static UpdateManager? ForInstalledCopy(Action<UpdateManager> notify)
    {
        try
        {
            var root = Path.GetFullPath(Path.Combine(AppContext.BaseDirectory, ".."));
            var installed = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Programs", "LumaDeck");
            if (!string.Equals(root, installed, StringComparison.OrdinalIgnoreCase) ||
                File.ReadAllText(Path.Combine(root, "LumaDeck.install")).Trim() != "LumaDeck per-user v1") return null;
            var info = FileVersionInfo.GetVersionInfo(Path.Combine(root, "LumaDeck.exe"));
            if (info.ProductName != "LumaDeck" || !Version.TryParse(info.FileVersion, out var current) ||
                current.Build < 0 || current.Revision != -1) return null;
            return new UpdateManager(Path.Combine(root, "LumaDeck.data", "Updates"), current,
                UpdateFeed.CreateClient(), UpdateFeed.PublicKey, StartInstaller, notify);
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or System.ComponentModel.Win32Exception)
        { return null; }
    }

    internal UpdateManager(string directory, Version current, HttpClient http, string key,
        Func<string, Process> launch, Action<UpdateManager> notify)
    {
        this.directory = directory;
        this.current = current;
        this.http = http;
        feed = new UpdateFeed(http, key);
        this.launch = launch;
        this.notify = notify;
        try
        {
            EnsureDirectory();
            if (File.Exists(Preferences))
                options = JsonSerializer.Deserialize<Options>(SmallFile(Preferences)) ?? throw new InvalidDataException();
            else Write(Preferences, JsonSerializer.SerializeToUtf8Bytes(options));
            Status = IdleStatus();
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or InvalidDataException or JsonException)
        {
            options = new(false, false, default);
            Status = "更新偏好无法读取，自动更新已暂停";
        }
    }

    private void EnsureDirectory()
    {
        if ((Directory.CreateDirectory(directory).Attributes & FileAttributes.ReparsePoint) != 0)
            throw new IOException();
    }

    private static byte[] SmallFile(string path)
    {
        using var file = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read);
        if (file.Length is <= 0 or > UpdateFeed.MaxManifest) throw new InvalidDataException();
        byte[] bytes = new byte[file.Length];
        file.ReadExactly(bytes);
        return bytes;
    }

    private static void Write(string path, byte[] bytes)
    {
        string temp = path + ".tmp";
        File.Delete(temp);
        using (var stream = new FileStream(temp, FileMode.CreateNew, FileAccess.Write, FileShare.None))
            stream.Write(bytes);
        File.Move(temp, path, true);
    }

    private string IdleStatus() => Ready ? $"v{NewVersion} 已就绪，等待确认"
        : release != null ? $"发现新版本 v{NewVersion}"
        : !AutoCheck ? "已关闭自动检查，仍可手动检查"
        : options.LastAttempt == default ? "每天自动检查一次，安装前会请你确认"
        : $"上次检查 {options.LastAttempt.ToLocalTime():MM-dd HH:mm}";

    private void State(string message)
    {
        Status = message;
        if (!disposed) Changed?.Invoke();
    }

    private void Save(Options next)
    {
        EnsureDirectory();
        Write(Preferences, JsonSerializer.SerializeToUtf8Bytes(next));
        options = next;
    }

    internal void SetAutoCheck(bool enabled) => Change(options with { AutoCheck = enabled });
    internal void SetAutoDownload(bool enabled) => Change(options with { AutoDownload = enabled });

    private void Change(Options next)
    {
        if (disposed || installing || options == next) return;
        try { Save(next); }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
        {
            State("更新偏好保存失败，请检查磁盘空间或写入权限");
            return;
        }
        if (!AutoCheck || !AutoDownload)
        {
            if (background && (!AutoCheck || downloading)) operation?.Cancel();
            notified = null;
        }
        if (!Busy) State(IdleStatus());
        else Changed?.Invoke();
        if (AutoCheck && !Busy)
        {
            if (AutoDownload && release != null && !Ready) _ = RunAsync(Job.Download, true);
            else _ = RunDueAsync();
        }
    }

    internal async Task StartAsync()
    {
        var token = lifetime.Token;
        try
        {
            await RestoreAsync();
            await Task.Delay(TimeSpan.FromSeconds(35), token);
            if (!Busy && release == null && !File.Exists(Manifest)) DiscardPackage();
            while (!token.IsCancellationRequested)
            {
                await RunDueAsync();
                await Task.Delay(TimeSpan.FromMinutes(15), token);
            }
        }
        catch (OperationCanceledException) when (token.IsCancellationRequested) { }
    }

    internal async Task RestoreAsync()
    {
        if (restored || disposed) return;
        restored = true;
        await RunAsync(Job.Restore, false);
    }

    internal async Task RunDueAsync()
    {
        if (!AutoCheck || Busy || disposed) return;
        var now = DateTimeOffset.UtcNow;
        if (options.LastAttempt > now || now - options.LastAttempt >= TimeSpan.FromDays(1))
            await RunAsync(Job.Check, true);
        else if (Ready && AutoDownload) NotifyOnce();
    }

    private void NotifyOnce()
    {
        if (disposed || !Ready || !AutoCheck || !AutoDownload || release is null || notified == release.Version) return;
        notified = release.Version;
        notify(this);
    }

    internal Task CheckAsync() => RunAsync(Job.Check, false);
    internal Task DownloadAsync() => RunAsync(Job.Download, false);
    internal Task InstallAsync() => RunAsync(Job.Install, false);

    private enum Job { Restore, Check, Download, Install }

    private void Forget()
    {
        release = null;
        Ready = false;
        notified = null;
        File.Delete(Manifest);
        DiscardPackage();
    }

    // On automatic restart the previous installer can still be exiting.
    // It is never eligible without a separate, verified pending manifest.
    private void DiscardPackage()
    {
        try { File.Delete(Installer); }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException) { }
    }

    private async Task RunAsync(Job job, bool automatic)
    {
        if (disposed || Busy || (automatic && !AutoCheck)) return;
        if (job == Job.Install && (!Ready || release == null)) return;
        if (job == Job.Download && (Ready || release == null)) return;

        using var cts = CancellationTokenSource.CreateLinkedTokenSource(lifetime.Token);
        var token = cts.Token;
        operation = cts;
        installing = job == Job.Install;
        background = automatic;
        bool announce = false;
        try
        {
            EnsureDirectory();
            if (job == Job.Restore)
            {
                File.Delete(Installer + ".part");
                if (!File.Exists(Manifest)) { DiscardPackage(); return; }
                var cached = feed.Read(SmallFile(Manifest));
                if (cached.Version <= current) { Forget(); return; }
                release = cached;
                if (File.Exists(Installer))
                {
                    State("正在校验上次下载的更新…");
                    using var file = await UpdateFeed.VerifyAsync(cached, Installer, token);
                    Ready = true;
                }
                State(IdleStatus());
                return;
            }
            if (job == Job.Install)
            {
                State("正在重新校验安装包…");
                var checkedRelease = feed.Read(SmallFile(Manifest));
                if (checkedRelease.Version <= current || checkedRelease.Version != release!.Version || checkedRelease.Hash != release.Hash)
                    throw new InvalidDataException();
                Process process;
                using (var file = await UpdateFeed.VerifyAsync(checkedRelease, Installer, token))
                {
                    token.ThrowIfCancellationRequested();
                    process = launch(Installer);
                }
                using (process)
                {
                    State("正在安装，即将重新打开 LumaDeck…");
                    // Inno asks the parent to exit. If that failed, the old UI can still report it.
                    await process.WaitForExitAsync(token);
                    if (process.ExitCode != 0) State("安装未完成，请检查空间或稍后再试");
                }
                return;
            }
            if (job == Job.Check)
            {
                State("正在检查更新…");
                Save(options with { LastAttempt = DateTimeOffset.UtcNow });
                var latest = await feed.LatestAsync(token);
                token.ThrowIfCancellationRequested();
                if (latest == null || latest.Version <= current)
                {
                    Forget();
                    State(latest == null ? "暂无可用的签名更新" : "已是最新版本");
                    return;
                }
                if (latest.Version != release?.Version || latest.Hash != release.Hash)
                {
                    Forget();
                    Write(Manifest, latest.Manifest);
                    release = latest;
                }
                if (Ready || !AutoCheck || !AutoDownload)
                {
                    State(IdleStatus());
                    announce = automatic && Ready;
                    return;
                }
                background = true;
            }
            downloading = true;
            State($"正在下载 v{NewVersion}…");
            await feed.DownloadAsync(release!, Installer, token);
            token.ThrowIfCancellationRequested();
            Ready = true;
            State(IdleStatus());
            announce = automatic;
        }
        catch (OperationCanceledException) when (token.IsCancellationRequested) { State(IdleStatus()); }
        catch (Exception ex) when (ex is InvalidDataException or JsonException or CryptographicException or FormatException)
        {
            if (job is Job.Restore or Job.Install)
            {
                try { Forget(); } catch (Exception io) when (io is IOException or UnauthorizedAccessException) { }
            }
            State("更新校验失败，已拦截，请重新检查");
        }
        catch (Exception ex) when (ex is OperationCanceledException or HttpRequestException)
        { State("无法连接更新服务，请稍后重试"); }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or System.ComponentModel.Win32Exception or InvalidOperationException)
        {
            if (installing && !File.Exists(Installer)) Ready = false;
            if (installing && !File.Exists(Manifest)) { Ready = false; release = null; }
            State("更新未完成，请检查本地文件和网络后重试");
        }
        finally
        {
            operation = null;
            background = downloading = installing = false;
            if (!disposed) Changed?.Invoke();
            if (announce) NotifyOnce();
        }
    }

    private static Process StartInstaller(string path)
    {
        var start = new ProcessStartInfo(path) { UseShellExecute = false, WorkingDirectory = Path.GetDirectoryName(path)! };
        foreach (var item in new[] { "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-", "/LUMAUPDATE=1" })
            start.ArgumentList.Add(item);
        return Process.Start(start) ?? throw new InvalidOperationException();
    }

    internal void OpenReleaseNotes()
    {
        try
        {
            var url = UpdateFeed.Releases + (NewVersion is string v ? "/tag/v" + v : "/latest");
            Process.Start(new ProcessStartInfo(url) { UseShellExecute = true })?.Dispose();
        }
        catch (Exception ex) when (ex is System.ComponentModel.Win32Exception or InvalidOperationException)
        { State("无法打开发布页面"); }
    }

    public void Dispose()
    {
        if (disposed) return;
        disposed = true;
        lifetime.Cancel();
        http.Dispose();
        lifetime.Dispose();
    }
}
