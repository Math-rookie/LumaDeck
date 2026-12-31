// Offline, with the actual installer bytes. Never execute an installer or open a real socket.
using BrimDeck;
using System.Diagnostics;
using System.Net;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;

var path = Path.GetFullPath(args.Single());
var file = new FileInfo(path);
var fileVersion = Version.Parse(FileVersionInfo.GetVersionInfo(path).FileVersion!.Trim());
var ver = Version.Parse(fileVersion.ToString(3));
var old = new Version(0, 0, 0);
string digest;
using (var input = File.OpenRead(path)) digest = Convert.ToHexString(await SHA256.HashDataAsync(input));
var temp = Directory.CreateTempSubdirectory("LumaUpdates-");
int count = 0;
void Check(bool condition, string note)
{
    if (!condition) throw new Exception(note);
    Console.WriteLine($"OK {++count}. {note}");
}
using var signer = ECDsa.Create(ECCurve.NamedCurves.nistP256);
string key = Convert.ToBase64String(signer.ExportSubjectPublicKeyInfo());
byte[] Signed(string version, string sha256, long size)
{
    var data = Encoding.UTF8.GetBytes(FormattableString.Invariant($"LumaDeck\nwin-x64\n{version}\n{size}\n{sha256}\n"));
    var signature = Convert.ToBase64String(signer.SignData(data, HashAlgorithmName.SHA256));
    return JsonSerializer.SerializeToUtf8Bytes(new { version, size, sha256, signature });
}
var valid = Signed(ver.ToString(), digest, file.Length);
int launches = 0, notices = 0;
string Dir(string name) => Path.Combine(temp.FullName, name);
string Exe(string name) => Path.Combine(Dir(name), "LumaDeck-Setup.exe");
UpdateManager Start(string name, Feed source, Version? current = null, string? pin = null) =>
    new(Dir(name), current ?? old, new HttpClient(source), pin ?? key, p =>
    {
        if (p != Exe(name)) throw new Exception("unexpected executable");
        launches++;
        throw new InvalidOperationException("Launch intercepted by offline test");
    }, m => { if (!m.Ready || m.Busy) throw new Exception("notification before validation"); notices++; });
Feed Source() => new(path, valid, ver);

try
{
    var source = Source();
    using (var app = Start("auto", source))
    {
        Check(app.AutoCheck && app.AutoDownload, "defaults on");
        await app.RestoreAsync();
        await app.RunDueAsync();
        Check(app.Ready && app.NewVersion == ver.ToString() && File.Exists(Exe("auto")), "automatic download and PE verification");
        await app.RunDueAsync();
        Check(source.Manifests == 1 && source.Downloads == 1 && launches == 0 && notices == 1, "daily scheduling, one notice, no unattended install");
    }
    source = Source();
    using (var app = Start("auto", source))
    {
        await app.RestoreAsync();
        await app.RunDueAsync();
        Check(app.Ready && source.Manifests == 0 && launches == 0, "restart keeps validated cache and daily limit");
        await app.InstallAsync();
        Check(launches == 1 && !app.Busy, "explicit install hands only the verified local file to the launcher");
        using (var changed = File.OpenWrite(Exe("auto"))) changed.WriteByte(0);
        await app.InstallAsync();
        Check(launches == 1 && !app.Ready && !File.Exists(Exe("auto")), "modified installer blocked at handoff");
    }

    source = Source();
    using (var app = Start("disabled", source))
    {
        app.SetAutoCheck(false);
        await app.RunDueAsync();
        Check(source.Manifests == 0, "disabled stops automatic requests");
    }
    source = Source();
    using (var app = Start("disabled", source))
    {
        await app.RestoreAsync();
        await app.RunDueAsync();
        Check(!app.AutoCheck && source.Manifests == 0, "choice persists across restart");
        await app.CheckAsync();
        Check(source.Manifests == 1 && source.Downloads == 0 && !app.Ready, "manual check with automation off does not download");
        await app.DownloadAsync();
        Check(app.Ready && launches == 1, "manual download still awaits confirmation");
    }
    source = Source();
    using (var app = Start("manual-download", source))
    {
        app.SetAutoDownload(false);
        await app.RunDueAsync();
        Check(source.Manifests == 1 && source.Downloads == 0, "check only");
    }
    foreach (var v in new[] { ver, new Version(65535, 65535, 65535) })
    {
        source = Source();
        using var app = Start("not-new", source, v);
        await app.CheckAsync();
        Check(!app.Ready && app.NewVersion == null && source.Downloads == 0, "same or older release ignored relative to " + v);
    }
    source = Source();
    source.Mode = "hold";
    using (var app = Start("cancel", source))
    {
        var job = app.RunDueAsync();
        await source.Started.Task.WaitAsync(TimeSpan.FromSeconds(5));
        await app.CheckAsync();
        app.SetAutoCheck(false);
        await job.WaitAsync(TimeSpan.FromSeconds(5));
        Check(!app.Ready && !app.Busy && source.Manifests == 1 && !File.Exists(Exe("cancel")), "disable during download cancels, concurrent request coalesced");
    }

    foreach (string mode in new[] { "signature", "size", "hash", "redirect", "missing", "bad-version", "huge", "offline", "truncated", "oversize", "mismatch" })
    {
        source = Source();
        source.Mode = mode;
        if (mode == "signature") source.Document = Encoding.UTF8.GetBytes(Encoding.UTF8.GetString(valid).Replace(digest, new string('A', 64)));
        if (mode == "size") source.Document = Signed(ver.ToString(), digest, file.Length + 1);
        if (mode == "hash") source.Document = Signed(ver.ToString(), new string('B', 64), file.Length);
        if (mode == "bad-version") source.Document = Signed("v2.0.0/../", digest, file.Length);
        if (mode == "huge") source.Document = new byte[8193];
        if (mode == "oversize") source.Document = Signed("1.0.0", digest, 268435457);
        if (mode == "mismatch") source.Document = Signed("99.99.99", digest, file.Length);
        using var app = Start(mode, source);
        await app.CheckAsync();
        await app.InstallAsync();
        Check(!app.Ready && !app.Busy && launches == 1 && !File.Exists(Exe(mode)) && !File.Exists(Exe(mode) + ".part"), mode + " rejected without executing");
        if (mode is "signature" or "huge" or "bad-version" or "redirect" or "oversize") Check(source.Downloads == 0, mode + " prevented download");
    }

    source = Source();
    using (var app = Start("stale", source))
    {
        await app.CheckAsync();
        var original = Path.Combine(Dir("stale"), "pending.json");
        File.WriteAllText(original, "{}");
        await app.InstallAsync();
        Check(!app.Ready && launches == 1, "manifest changed after confirmation");
    }

    string manifest = Path.Combine(file.DirectoryName!, "LumaDeck-update.json");
    if (File.Exists(manifest))
    {
        source = Source();
        source.Document = File.ReadAllBytes(manifest);
        using var app = Start("release", source, old, UpdateFeed.PublicKey);
        await app.RunDueAsync();
        Check(app.Ready && app.NewVersion == ver.ToString() && launches == 1, "production signature and final package verified using embedded public key");
        await app.InstallAsync();
        Check(launches == 2, "production package launch intercepted after explicit request");
    }
    Console.WriteLine($"PASS {count} offline update checks using {ver}; no executable launched.");
}
finally
{
    if (string.Equals(temp.Parent?.FullName, Path.TrimEndingDirectorySeparator(Path.GetFullPath(Path.GetTempPath())), StringComparison.OrdinalIgnoreCase)
        && temp.Name.StartsWith("LumaUpdates-", StringComparison.Ordinal) && temp.LinkTarget == null)
        temp.Delete(true);
}

sealed class Feed(string path, byte[] document, Version version) : HttpMessageHandler
{
    public int Manifests, Downloads;
    public string Mode = "";
    public byte[] Document = document;
    public readonly TaskCompletionSource Started = new(TaskCreationOptions.RunContinuationsAsynchronously);
    protected override async Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken token)
    {
        var url = request.RequestUri!.AbsoluteUri;
        if (request.Method != HttpMethod.Get || request.Headers.Authorization != null || request.Content != null)
            throw new Exception("unexpected headers or body");
        if (url == UpdateFeed.Releases + "/latest/download/LumaDeck-update.json")
        {
            Manifests++;
            if (Mode == "missing") return new(HttpStatusCode.NotFound);
            if (Mode == "offline") throw new HttpRequestException();
            if (Mode == "redirect") return new(HttpStatusCode.Redirect) { Headers = { Location = new Uri("http://example.invalid/") } };
            return new(HttpStatusCode.OK) { Content = new ByteArrayContent(Document) };
        }
        if (url != UpdateFeed.Releases + $"/download/v{version}/LumaDeck-Setup.exe" &&
            !(Mode == "mismatch" && url == UpdateFeed.Releases + "/download/v99.99.99/LumaDeck-Setup.exe"))
            throw new Exception("unexpected endpoint");
        Downloads++;
        Started.TrySetResult();
        if (Mode == "hold") await Task.Delay(Timeout.Infinite, token);
        if (Mode == "truncated") return new(HttpStatusCode.OK) { Content = new ByteArrayContent([0x4d, 0x5a]) };
        return new(HttpStatusCode.OK) { Content = new StreamContent(File.OpenRead(path)) };
    }
}
