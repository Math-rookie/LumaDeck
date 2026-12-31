// The release channel has no remote commands, paths or executable URLs.
using System.Diagnostics;
using System.IO;
using System.Net;
using System.Net.Http;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;

namespace BrimDeck;

internal sealed record UpdateRelease(Version Version, long Size, string Hash, byte[] Manifest);

internal sealed class UpdateFeed(HttpClient http, string key)
{
    internal const string PublicKey = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEzeMNLcRGL5xbdvyRDL5XZt6T/vNLiY/pZBiozupj9DbKpKGXQd6+bXr5BLzZY7em2U350Thh9n/4uXPeSESUgg==";
    internal const string Releases = "https://github.com/Math-rookie/LumaDeck/releases";
    internal const int MaxManifest = 8192;

    internal static HttpClient CreateClient() => new(new HttpClientHandler {
        AllowAutoRedirect = false, UseCookies = false, UseDefaultCredentials = false,
        MaxResponseHeadersLength = 32
    }) { Timeout = TimeSpan.FromSeconds(35) };

    internal UpdateRelease Read(byte[] bytes)
    {
        if (bytes.Length > MaxManifest) throw new InvalidDataException();
        using var json = JsonDocument.Parse(bytes, new JsonDocumentOptions { MaxDepth = 2 });
        var doc = json.RootElement;
        if (doc.ValueKind != JsonValueKind.Object || doc.EnumerateObject().Count() != 4 ||
            !doc.TryGetProperty("version", out var tag) || tag.ValueKind != JsonValueKind.String ||
            !Version.TryParse(tag.GetString(), out var version) || version.ToString() != tag.GetString() ||
            version.Build < 0 || version.Revision != -1 || version.Major > 65535 || version.Minor > 65535 || version.Build > 65535 ||
            !doc.TryGetProperty("size", out var length) || length.ValueKind != JsonValueKind.Number ||
            !length.TryGetInt64(out var size) || size is < 1 or > 268435456 ||
            !doc.TryGetProperty("sha256", out var sha) || sha.ValueKind != JsonValueKind.String ||
            sha.GetString() is not { Length: 64 } hash || hash.Any(c => !char.IsAsciiHexDigitUpper(c)) ||
            !doc.TryGetProperty("signature", out var sig) || sig.ValueKind != JsonValueKind.String)
            throw new InvalidDataException();
        var signature = Convert.FromBase64String(sig.GetString()!);
        var message = Encoding.UTF8.GetBytes(FormattableString.Invariant($"LumaDeck\nwin-x64\n{version}\n{size}\n{hash}\n"));
        using var signer = ECDsa.Create();
        signer.ImportSubjectPublicKeyInfo(Convert.FromBase64String(key), out _);
        if (signature.Length != 64 || !signer.VerifyData(message, signature, HashAlgorithmName.SHA256, DSASignatureFormat.IeeeP1363FixedFieldConcatenation))
            throw new InvalidDataException();
        return new UpdateRelease(version, size, hash, bytes);
    }

    private async Task<HttpResponseMessage> GetAsync(string path, CancellationToken token)
    {
        var uri = new Uri(Releases + path);
        for (int redirects = 0; redirects <= 5; redirects++)
        {
            if (uri.Scheme != "https" || !uri.IsDefaultPort || uri.UserInfo.Length != 0 ||
                uri.IdnHost is not ("github.com" or "release-assets.githubusercontent.com" or "objects.githubusercontent.com" or "github-releases.githubusercontent.com"))
                throw new InvalidDataException();
            using var request = new HttpRequestMessage(HttpMethod.Get, uri);
            request.Headers.UserAgent.ParseAdd("LumaDeck-Updater/1");
            var response = await http.SendAsync(request, HttpCompletionOption.ResponseHeadersRead, token).ConfigureAwait(false);
            if ((int)response.StatusCode is not (301 or 302 or 303 or 307 or 308)) return response;
            using (response) uri = new Uri(uri, response.Headers.Location ?? throw new InvalidDataException());
        }
        throw new InvalidDataException();
    }

    internal async Task<UpdateRelease?> LatestAsync(CancellationToken token)
    {
        using var timeout = CancellationTokenSource.CreateLinkedTokenSource(token);
        timeout.CancelAfter(TimeSpan.FromSeconds(45));
        using var res = await GetAsync("/latest/download/LumaDeck-update.json", timeout.Token).ConfigureAwait(false);
        // Older public releases predate the signed feed.
        if (res.StatusCode == HttpStatusCode.NotFound) return null;
        res.EnsureSuccessStatusCode();
        if (res.StatusCode != HttpStatusCode.OK || res.Content.Headers.ContentLength > MaxManifest) throw new InvalidDataException();
        await using var input = await res.Content.ReadAsStreamAsync(timeout.Token).ConfigureAwait(false);
        var data = new byte[MaxManifest + 1];
        int read = await input.ReadAtLeastAsync(data, data.Length, false, timeout.Token).ConfigureAwait(false);
        return Read(data[..read]);
    }

    internal async Task DownloadAsync(UpdateRelease release, string destination, CancellationToken token)
    {
        using var timeout = CancellationTokenSource.CreateLinkedTokenSource(token);
        timeout.CancelAfter(TimeSpan.FromMinutes(15));
        using var res = await GetAsync($"/download/v{release.Version}/LumaDeck-Setup.exe", timeout.Token).ConfigureAwait(false);
        res.EnsureSuccessStatusCode();
        if (res.StatusCode != HttpStatusCode.OK || res.Content.Headers.ContentLength is long n && n != release.Size)
            throw new InvalidDataException();
        await using var input = await res.Content.ReadAsStreamAsync(timeout.Token).ConfigureAwait(false);
        // A killed process only leaves a non-executable partial file. The next attempt replaces it.
        var temp = destination + ".part";
        File.Delete(temp);
        try
        {
            await using (var sink = new FileStream(temp, FileMode.CreateNew, FileAccess.Write, FileShare.None, 81920, true))
            {
                var buffer = new byte[81920];
                long total = 0;
                using var hash = IncrementalHash.CreateHash(HashAlgorithmName.SHA256);
                int size;
                while ((size = await input.ReadAsync(buffer, timeout.Token).ConfigureAwait(false)) > 0)
                {
                    total += size;
                    if (total > release.Size) throw new InvalidDataException();
                    hash.AppendData(buffer, 0, size);
                    await sink.WriteAsync(buffer.AsMemory(0, size), timeout.Token).ConfigureAwait(false);
                }
                if (total != release.Size || Convert.ToHexString(hash.GetHashAndReset()) != release.Hash)
                    throw new InvalidDataException();
            }
            CheckVersion(temp, release.Version);
            token.ThrowIfCancellationRequested();
            File.Move(temp, destination, true);
        }
        finally { File.Delete(temp); }
    }

    private static void CheckVersion(string file, Version version)
    {
        var info = FileVersionInfo.GetVersionInfo(file);
        if (info.ProductName?.TrimEnd() != "LumaDeck" || info.FileVersion?.TrimEnd() != version + ".0")
            throw new InvalidDataException();
    }

    // Keep deny-write/delete sharing in force until the verified installer process is created.
    internal static async Task<FileStream> VerifyAsync(UpdateRelease release, string file, CancellationToken token)
    {
        if ((File.GetAttributes(file) & FileAttributes.ReparsePoint) != 0) throw new InvalidDataException();
        var stream = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.Read, 81920, true);
        try
        {
            if (stream.Length != release.Size || Convert.ToHexString(await SHA256.HashDataAsync(stream, token).ConfigureAwait(false)) != release.Hash)
                throw new InvalidDataException();
            CheckVersion(file, release.Version);
            return stream;
        }
        catch { stream.Dispose(); throw; }
    }
}
