using System.Globalization;
using System.Net;
using System.Text;
using System.Text.Json;
using BrimDeck.Core;

namespace UsageChecks;

// Never delegates to a real HTTP handler. Record unexpected calls too, even when the service catches errors.
internal sealed class FixtureHttp : HttpMessageHandler
{
    public int Codex, Catalog, Other;
    public int Calls => Codex + Catalog + Other;
    public const string FakeToken = "synthetic-local-test-only";

    protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken)
    {
        string json;
        if (request.Method == HttpMethod.Get &&
            request.RequestUri?.AbsoluteUri == "https://chatgpt.com/backend-api/wham/usage" &&
            request.Headers.Authorization?.Scheme == "Bearer" && request.Headers.Authorization.Parameter == FakeToken)
        {
            Interlocked.Increment(ref Codex);
            json = """
                {"plan_type":"plus","rate_limit":{
                  "primary_window":{"used_percent":22,"limit_window_seconds":18000,"reset_after_seconds":600},
                  "secondary_window":{"used_percent":43,"limit_window_seconds":604800,"reset_after_seconds":5000}}}
                """;
        }
        else if (request.Method == HttpMethod.Get &&
                 request.RequestUri?.AbsoluteUri == "https://openrouter.ai/api/v1/models" &&
                 request.Headers.Authorization is null)
        {
            Interlocked.Increment(ref Catalog);
            json = """
                {"data":[{"id":"fixture/synthetic-model","pricing":{
                  "prompt":"0.000002","completion":"0.000009","input_cache_read":"0.0000002","input_cache_write":"0.000004"}}]}
                """;
        }
        else
        {
            Interlocked.Increment(ref Other);
            return Task.FromResult(new HttpResponseMessage(HttpStatusCode.BadRequest));
        }
        return Task.FromResult(new HttpResponseMessage(HttpStatusCode.OK)
        {
            Content = new StringContent(json, Encoding.UTF8, "application/json")
        });
    }
}

// In-memory replacements for the two SQLite readers and the official CLI.
internal sealed class FixtureDesktop(string openCode, string antigravity, DateTimeOffset now) : IDesktopSources
{
    public int Discovery, Unexpected, Tables, Blobs;
    public AntigravityCliResult Cli = new(AntigravityCliStatus.NotInstalled);
    public Task<AntigravityCliResult> ReadAntigravityCliAsync(CancellationToken cancellation)
    {
        Interlocked.Increment(ref Discovery);
        cancellation.ThrowIfCancellationRequested();
        return Task.FromResult(Cli);
    }

    public IReadOnlyList<string?[]>? QueryDatabase(string database, string sql)
    {
        if (database == openCode && sql.StartsWith("SELECT ", StringComparison.Ordinal))
        {
            if (sql.Contains("FROM sqlite_master ")) return [["session_message"], ["message"]];
            bool modern = sql.Contains("FROM session_message ");
            if (modern || sql.Contains("FROM message "))
            {
                Interlocked.Increment(ref Tables);
                string stamp = now.AddMinutes(-10).ToUnixTimeMilliseconds().ToString(CultureInfo.InvariantCulture);
                // Same id twice. Prefer the 2.x values. Reasoning is counted in output.
                return [["id1", "s", stamp, modern ? "oc-new" : null, "old",
                    modern ? "100" : "975", "20", "4", "30", "6", "9.99"]];
            }
        }
        Interlocked.Increment(ref Unexpected);
        return null;
    }

    public bool ReadBlobs(string database, string sql, Action<ReadOnlySpan<byte>> visit)
    {
        if (database == antigravity && sql.StartsWith("SELECT ", StringComparison.Ordinal))
        {
            if (sql.Contains("FROM gen_metadata ")) return true;
            if (sql.Contains("FROM steps "))
            {
                Interlocked.Increment(ref Blobs);
                // Wire-format fixture: creation time in field 1, counters in field 9.
                var time = new List<byte> { 8 };
                long seconds = now.AddMinutes(-12).ToUnixTimeSeconds();
                while (seconds >= 128) { time.Add((byte)((seconds & 127) | 128)); seconds >>= 7; }
                time.Add((byte)seconds);
                byte[] usage = [16, 42, 24, 17, 32, 3, 40, 8, 58, 2, 65, 66];
                byte[] step = [10, (byte)time.Count, .. time, 74, (byte)usage.Length, .. usage];
                visit(step);
                visit(step); // identical step from a duplicated record
                return true;
            }
        }
        Interlocked.Increment(ref Unexpected);
        return false;
    }
}

internal static class Logs
{
    public const string Model = "fixture-check-price";
    public const string Context = "{\"type\":\"turn_context\",\"payload\":{\"model\":\"fixture-check-price\"}}\n";
    public static string Event(DateTimeOffset when, int cumulative) => JsonSerializer.Serialize(new
    {
        timestamp = when, type = "event_msg", payload = new
        {
            type = "token_count",
            info = new
            {
                total_token_usage = new { total_tokens = cumulative },
                last_token_usage = new { input_tokens = 1320, cached_input_tokens = 1100, cache_write_input_tokens = 20, output_tokens = 50, reasoning_output_tokens = 31 }
            },
            rate_limits = new
            {
                primary = new { used_percent = 27.5, window_minutes = 300, resets_at = when.AddHours(2).ToUnixTimeSeconds() },
                secondary = new { used_percent = 71, window_minutes = 10080, resets_at = when.AddDays(2).ToUnixTimeSeconds() }
            }
        }
    }) + "\n";
}
