// BrimDeck Lite | adapted from BrimDeck v1.4.4 for personal use.
using System.Net;
using System.Net.Http.Headers;
using System.Text;
using System.Text.Json;

namespace BrimDeck.Core;

public sealed record LocalEndpoint(int Port, string Scheme, string Token);
public interface IDesktopSources
{
    Task<IReadOnlyList<LocalEndpoint>> FindAntigravityAsync(CancellationToken cancellation);
    // Whether the last FindAntigravityAsync found Antigravity's language server without endpoints because its command line
    // could not be read (Antigravity runs as administrator) and it wrote no service file.
    bool AntigravityUnreadable => false;
    // Runs a read-only query against a local SQLite database; null means the database could not be opened or queried.
    IReadOnlyList<string?[]>? QueryDatabase(string database, string sql) => null;
    // Visit one binary column while each SQLite row is valid. Discard partial results on failure.
    bool ReadBlobs(string database, string sql, Action<ReadOnlySpan<byte>> visit) => false;
}

public sealed class UsageService(IDesktopSources desktop, DataLocations? locations = null, HttpClient? http = null, Func<DateTimeOffset>? clock = null) : IDisposable
{
    private readonly HttpClient _http = http ?? new(new HttpClientHandler { AllowAutoRedirect = false }) { Timeout = TimeSpan.FromSeconds(12) };
    private readonly DataLocations _locations = locations ?? DataLocations.Detect();
    private readonly Func<DateTimeOffset> _clock = clock ?? (() => DateTimeOffset.Now);
    private readonly System.Collections.Concurrent.ConcurrentDictionary<ProviderId, LogReader> _logs = new();
    public TimeSpan Deadline { get; init; } = TimeSpan.FromSeconds(90);
    private readonly AntigravityUsage _antigravity = new();
    private readonly SqliteUsageCache _sqliteCache = new();
    private HttpClient? _antigravityHttp;
    private volatile HashSet<int> _antigravityPorts = [];
    private readonly object _antigravityHttpGate = new();
    private sealed record AntigravityReading(DateTimeOffset Time, List<UsageMetric> Metrics, string Plan, string PlanSource, string Source, bool FromCli, bool Restored = false);
    private sealed class AntigravityState
    {
        public AntigravityReading? Reading;

    }
    private readonly AntigravityState _antigravityState = new();
    private readonly SemaphoreSlim _gate = new(1);
    private static string Clock(DateTimeOffset time, DateTimeOffset now) => time.Wall().ToString(time.Wall().Date == now.Wall().Date ? "HH:mm" : "MM-dd HH:mm");
    public async Task<List<ProviderSnapshot>> RefreshAsync(DeckSettings settings, CancellationToken cancellation = default, DateTime? usageStart = null,
        Action<IReadOnlyList<ProviderSnapshot>>? progress = null, bool backgroundCompletion = false)
    {
        await _gate.WaitAsync(cancellation);
        try
        {

            using var deadline = CancellationTokenSource.CreateLinkedTokenSource(cancellation);
            deadline.CancelAfter(Deadline);
            var required = settings.RequiredProviders
                .Where(id=>id is ProviderId.Codex or ProviderId.Antigravity or ProviderId.OpenCode).ToList();
            // A history-only source must not trigger account discovery, even if live queries are enabled for other apps.
            var live = settings.LiveAccountQuota ? settings.QuotaApps.Select(app => app.QuotaSource).ToHashSet() : [];
            var tasks = required.Select(id => FetchAsync(id, usageStart, deadline.Token, cancellation, live.Contains(id))).ToList();
            var result = new List<ProviderSnapshot>();
            while (tasks.Count > 0)
            {
                var ready = await Task.WhenAny(tasks);
                tasks.Remove(ready);
                var row = await ready;
                // The panel and its drill-down both price the same API token counts.
                // LogReader publishes immutable snapshots. Only fork a list when
                // pricing fields actually need normalizing, never mutate the reader's copy.
                if (row.Entries.Exists(static e => e.ReportedCostUsd is not null || e.FittedCost))
                    row.Entries = row.Entries.ConvertAll(static e => e.ReportedCostUsd is null && !e.FittedCost
                        ? e : e with { ReportedCostUsd=null, FittedCost=false });
                result.Add(row);
                if (tasks.Count>0) progress?.Invoke(result.ToArray());
            }
            return result;
        }
        finally { _gate.Release(); }
    }

    private async Task<ProviderSnapshot> FetchAsync(ProviderId id, DateTime? usageStart, CancellationToken ct, CancellationToken lifetime, bool live)
    {
        try { return await Task.Run(()=>FetchCoreAsync(id, usageStart, ct, lifetime, live), ct); }
        catch (Exception ex) when (!lifetime.IsCancellationRequested)
        {
            bool timedOut = ex is OperationCanceledException;
            return new ProviderSnapshot(id)
            {
                UsageStart = usageStart?.Date ?? _clock().Wall().Date.AddDays(-29),
                StatusLabel = timedOut ? Loc.T("读取超时", "Timed out") : Loc.T("读取失败", "Read failed"),
                Status = timedOut ? Loc.T("读取超时，稍后重试", "Reading timed out. Retrying later.") : Loc.T("暂时无法读取数据，稍后重试", "The data cannot be read right now. Retrying later.")
            };

        }
    }
    private async Task<ProviderSnapshot> FetchCoreAsync(ProviderId id, DateTime? usageStart, CancellationToken ct, CancellationToken lifetime, bool live)
    {
        var now = _clock();
        var start = DeckTime.Moment(usageStart?.Date ?? now.Wall().Date.AddDays(-29));

        var snapshot = id == ProviderId.Codex
            ? _logs.GetOrAdd(id, _ => new()).Read(id, _locations.CodexHome, now, start.Wall())
            : new ProviderSnapshot(id) { UsageStart = start.Wall().Date };
        if (id == ProviderId.Antigravity) _antigravity.Read(snapshot, desktop, _locations.AntigravityConversations, start, now);
        if (id == ProviderId.OpenCode) OpenCodeUsage.Read(snapshot, desktop, _locations.OpenCodeDatabase, start, now, _sqliteCache);
        ct.ThrowIfCancellationRequested();
        // Reading local history must not open account files or discover live endpoints.
        if (!live)
        {
            snapshot.StatusLabel = snapshot.UsageAvailable ? Loc.T("本地记录", "Local records") : Loc.T("无本地记录", "No local records");
            snapshot.Status = snapshot.QuotaTime is { } stamp
                ? Loc.T($"本地额度记录 · {Clock(stamp, now)}", $"Local quota reading · {Clock(stamp, now)}")
                : Loc.T("实时查询已关闭，仅统计本机用量", "Live quota is off. Using local usage only.");
            return snapshot;
        }
        bool failed = false;
        try
        {
            switch (id)
            {
                case ProviderId.Codex:
                {
                    using var auth = ReadJson(Path.Combine(_locations.CodexHome, "auth.json"));
                    var tokens = auth?.RootElement.Get("tokens") ?? default;
                    var token = tokens.Get("access_token").Text();
                    if (token.Length == 0) { snapshot.StatusLabel = Loc.T("未连接", "Not connected"); snapshot.Status = Loc.T("请先登录 Codex", "Sign in to Codex first"); break; }
                    using var request = Bearer(HttpMethod.Get, "https://chatgpt.com/backend-api/wham/usage", token);
                    var account = tokens.Get("account_id").Text();
                    if (account.Length > 0) request.Headers.TryAddWithoutValidation("ChatGPT-Account-Id", account);
                    using var doc = await SendAsync(_http, request, ct);
                    var quotas = QuotaParser.Codex(doc.RootElement, now, true);
                    var personalLimit = QuotaParser.CodexPersonalLimit(doc.RootElement, now);
                    if (quotas.Count == 0 && personalLimit is null) throw new InvalidDataException();
                    // Use the account identity only in the in-memory reminder state.
                    snapshot.AccountKey = AccountScope(account);
                    snapshot.Quotas = quotas;
                    if (personalLimit is not null)
                        snapshot.Metrics = [.. quotas.Select(UsageMetric.FromQuota), personalLimit];
                    snapshot.Plan = doc.RootElement.Get("plan_type").Text();
                    snapshot.PlanSource = Loc.T("Codex 账户", "Codex account");
                    Connected(snapshot, Loc.T("Codex 账户", "Codex account"), now);
                    break;
                }
                case ProviderId.Antigravity:
                    await ReadAntigravityAsync(snapshot, now, start, ct, lifetime);
                    break;
                case ProviderId.OpenCode:
                    await ReadOpenCodeAsync(snapshot, now, ct);
                    break;

            }
        }
        catch (HttpRequestException ex)
        {
            failed = true;
            snapshot.StatusLabel = ex.StatusCode switch
            { HttpStatusCode.Unauthorized => Loc.T("登录已失效", "Sign-in expired"), HttpStatusCode.Forbidden => Loc.T("访问受限", "Access denied"), _ => Loc.T("暂不可用", "Unavailable") };
            snapshot.Status = ex.StatusCode switch
            {
                HttpStatusCode.Unauthorized or HttpStatusCode.Forbidden => Loc.T("登录已失效或账户接口拒绝访问，请在原应用重新登录",
                    "The sign-in has expired or the account API refused access. Sign in again in the original app."),
                HttpStatusCode.TooManyRequests => ex is RateLimitedException { RetryAt: { } at }
                    ? Loc.T($"请求频繁，{Clock(at, now)} 后自动重试", $"Too many requests. Retrying automatically after {Clock(at, now)}.")
                    : Loc.T("请求频繁，稍后自动重试", "Too many requests. Retrying automatically later."),
                _ => Loc.T("账户接口暂时不可用", "The account API is temporarily unavailable.")
            };
        }
        // The overall deadline (or WMI timeout) ends here too: what was read locally stays, and only the quota part is marked as not read.
        catch (Exception ex) when (ex is OperationCanceledException or TimeoutException && !lifetime.IsCancellationRequested)
        { failed = true; snapshot.StatusLabel = Loc.T("读取超时", "Timed out"); snapshot.Status = Loc.T("读取超时，稍后重试", "Reading timed out. Retrying later."); }
        catch (InvalidDataException)
        { failed = true; snapshot.StatusLabel = Loc.T("数据不可用", "Data unavailable"); snapshot.Status = Loc.T("数据格式发生变化，暂时无法读取配额", "The data format has changed, so the quota cannot be read for now."); }
        catch (System.Runtime.InteropServices.COMException)
        { failed = true; snapshot.StatusLabel = Loc.T("检测失败", "Detection failed"); snapshot.Status = Loc.T("本地服务检测失败，稍后重试", "Detecting the local service failed. Retrying later."); }
        catch (Exception ex) when (ex is IOException or JsonException or UnauthorizedAccessException or FormatException)
        { failed = true; snapshot.StatusLabel = Loc.T("读取失败", "Read failed"); snapshot.Status = Loc.T("暂时无法读取数据，稍后重试", "The data cannot be read right now. Retrying later."); }
        if (failed && id == ProviderId.Antigravity) TryShowRetainedAntigravity(snapshot, now, snapshot.StatusLabel, snapshot.Status);
        if (!snapshot.LiveQuota && snapshot.Quotas.Count > 0) snapshot.Source = Loc.T("本地配额快照 · 可能已过时", "Local quota snapshot · may be outdated");
        return snapshot;
    }

    public void RestoreLastReadings(IEnumerable<ProviderSnapshot> restored)
    {
        if (restored.FirstOrDefault(s=>s.Id==ProviderId.Antigravity && s.QuotaTime.HasValue && s.Metrics.Count>0) is { } a)
            lock (_antigravityState) _antigravityState.Reading = new(a.QuotaTime!.Value, a.Metrics.ToList(), a.Plan, a.PlanSource, a.Source, false, true);
    }
    private static bool StillHolds(UsageMetric metric, DateTimeOffset now) =>
        (metric.ResetAt is not { } reset || reset > now) && (metric.ExpiresAt is not { } end || end > now);
    private static bool Recent(DateTimeOffset time, DateTimeOffset now) => time <= now.AddMinutes(5) && now - time <= UsageLastSeen.MaxAge;
    private static bool ShowAntigravityReading(ProviderSnapshot snapshot, AntigravityReading reading, DateTimeOffset now,
        bool stale, string? statusLabel = null, string? reason = null)
    {
        if (stale && !Recent(reading.Time, now)) return false;
        var metrics = reading.Metrics.Where(m => StillHolds(m, now)).ToList();
        if (metrics.Count == 0) return false;
        snapshot.Quotas = [.. metrics.Where(m => m.Kind == MetricKind.Percent && m.Percent is not null)
            .Select(m => new Quota(m.Label, m.Percent!.Value, m.ResetAt, m.Window, m.Start))];
        snapshot.Metrics = metrics;
        snapshot.Plan = reading.Plan;
        snapshot.PlanSource = reading.PlanSource;
        Connected(snapshot, reading.Source, reading.Time);
        if (stale)
        {
            snapshot.IsStale = true;
            snapshot.StatusLabel = statusLabel ?? Loc.T("上次读取", "Last reading");
            var time = Clock(reading.Time, now);
            var prefix = (reason ?? "").TrimEnd('。', '.', ' ');
            snapshot.Status = prefix.Length > 0
                ? Loc.T($"{prefix}；显示 {time} 读取的额度", $"{prefix}; showing quota read at {time}")
                : Loc.T($"显示 {time} 读取的额度", $"Showing quota read at {time}");
        }
        return true;
    }

    private bool TryShowRetainedAntigravity(ProviderSnapshot snapshot, DateTimeOffset now, string statusLabel, string reason)
    {
        AntigravityReading? reading;
        lock (_antigravityState) reading = _antigravityState.Reading;
        return reading is not null && ShowAntigravityReading(snapshot, reading, now, stale: true, statusLabel, reason);
    }
    private HttpClient AntigravityClient()
    {
        if (_antigravityHttp is { } existing) return existing;
        lock (_antigravityHttpGate)
        {
            return _antigravityHttp ??= new HttpClient(new HttpClientHandler
            {
                AllowAutoRedirect = false, UseProxy = false,
                // Certificate exception is restricted to loopback ports owned by the detected Antigravity process.
                ServerCertificateCustomValidationCallback = (request, _, _, _) =>
                    request.RequestUri?.Host == "127.0.0.1" && _antigravityPorts.Contains(request.RequestUri.Port)
            }) { Timeout = TimeSpan.FromSeconds(3) };
        }
    }

    // Randomized for each process. Never serialized, logged or shown in a notification.
    private static string AccountScope(string id) => id.Length == 0 ? "" : StringComparer.OrdinalIgnoreCase.GetHashCode(id).ToString("X8");

    private async Task ReadAntigravityAsync(ProviderSnapshot snapshot, DateTimeOffset now, DateTimeOffset start, CancellationToken ct, CancellationToken lifetime)
    {
        var endpoints = await desktop.FindAntigravityAsync(ct);
        if (endpoints.Count > 0)
        {
            var ports = new HashSet<int>();
            foreach (var ep in endpoints) ports.Add(ep.Port);
            _antigravityPorts = ports;
        }
        var local = endpoints.Count > 0 ? AntigravityClient() : null;
        foreach (var endpoint in endpoints)
        {
            ct.ThrowIfCancellationRequested();
            try
            {
                using var status = await LocalCall(local!, endpoint, "GetUserStatus", new { }, ct);
                var plan = PlanParser.Antigravity(status.RootElement);
                var planSource = plan.Length > 0 ? Loc.T("Antigravity 本地账户服务", "Antigravity local account service") : "";
                var quotas = QuotaParser.Antigravity(status.RootElement);
                try
                {
                    using var summary = await LocalCall(local!, endpoint, "RetrieveUserQuotaSummary", new { }, ct);
                    var authoritative = QuotaParser.Antigravity(summary.RootElement);
                    if (authoritative.Count > 0) quotas = authoritative;
                }
                catch (Exception ex) when (ex is HttpRequestException or JsonException or TaskCanceledException) { }
                if (quotas.Count == 0) continue;
                var user = status.RootElement.Get("userStatus");
                var userId = user.Get("userId").Text();
                snapshot.AccountKey = AccountScope(userId.Length > 0 ? userId : user.Get("email").Text());
                snapshot.Plan = plan;
                snapshot.PlanSource = planSource;
                snapshot.Quotas = quotas;
                Connected(snapshot, Loc.T("Antigravity 本地服务", "Antigravity local service"), now);
                var metrics = snapshot.Metrics.ToList();
                lock (_antigravityState)
                {
                    _antigravityState.Reading = new(now, metrics, plan, planSource, snapshot.Source, FromCli: false);
                }
                return;
            }
            catch (Exception ex) when (ex is HttpRequestException or JsonException or TaskCanceledException) { }
        }
        ct.ThrowIfCancellationRequested();

        // Only fall back to the CLI when no local Antigravity app or IDE endpoint is running.
        // When a local endpoint exists but temporarily fails (e.g. poor network), keep the last reading instead of spawning agy.exe.
        if (endpoints.Count > 0)
        {
            var label = Loc.T("服务暂不可用", "Service unavailable");
            var reason = Loc.T("检测到 Antigravity，但本地用量服务暂不可用", "Antigravity was found, but its local usage service is unavailable.");
            if (!TryShowRetainedAntigravity(snapshot, now, label, reason))
            { snapshot.StatusLabel = label; snapshot.Status = reason; }
            return;
        }
        if (desktop.AntigravityUnreadable)
        {
            var label = Loc.T("无法读取", "Cannot read");
            var reason = Loc.T("Antigravity 以管理员身份运行，BrimDeck 无法读取。请以普通权限启动 Antigravity", "Antigravity runs as administrator, so BrimDeck cannot read it. Start Antigravity without administrator rights.");
            if (!TryShowRetainedAntigravity(snapshot, now, label, reason))
            { snapshot.StatusLabel = label; snapshot.Status = reason; }
            return;
        }

        var missing = Loc.T("未检测到 Antigravity 应用或 IDE 的本地用量服务", "The local usage service of the Antigravity app or IDE was not found.");
        if (!TryShowRetainedAntigravity(snapshot, now, Loc.T("上次读取", "Last reading"), missing))
        { snapshot.StatusLabel = Loc.T("服务未就绪", "Service not ready"); snapshot.Status = missing; }
    }
    private async Task ReadOpenCodeAsync(ProviderSnapshot snapshot, DateTimeOffset now, CancellationToken ct)
    {
        var credential = OpenCodeUsage.ReadCredential(desktop, _locations.OpenCodeDatabase, _locations.OpenCodeData, _sqliteCache);
        if (credential is null)
        {
            snapshot.StatusLabel = Loc.T("未连接", "Not connected");
            snapshot.Status = Loc.T("请先在 OpenCode 中登录 OpenCode Console", "Sign in to OpenCode Console in OpenCode first.");
            return;
        }
        if (credential.Expired(now))
        {
            snapshot.StatusLabel = Loc.T("登录已过期", "Sign-in expired");
            snapshot.Status = Loc.T("OpenCode 的登录已过期，在 OpenCode 中使用一次即可续期", "The OpenCode sign-in has expired. Using OpenCode once renews it.");
            return;
        }
        if (OpenCodeUsage.UsageAddress(credential.Server) is not { } address) throw new InvalidDataException();
        snapshot.Scope = "account";
        using var request = Bearer(HttpMethod.Get, address.AbsoluteUri, credential.Token);
        if (credential.Workspace.Length > 0) request.Headers.TryAddWithoutValidation("x-opencode-org-id", credential.Workspace);
        using var response = await _http.SendAsync(request, ct);
        if (response.StatusCode == HttpStatusCode.Forbidden)
        {
            // Cloudflare in front of opencode.ai answers 403 as well when it blocks a request; only OpenCode's own 403 means no Go.
            if ((await response.Content.ReadAsStringAsync(ct)).Contains("\"cloudflare_error\"", StringComparison.Ordinal)) throw new HttpRequestException(null, null, HttpStatusCode.ServiceUnavailable);
            snapshot.StatusLabel = Loc.T("未订阅 Go", "No Go plan");
            snapshot.Status = Loc.T("OpenCode 登录的工作区没有订阅 OpenCode Go", "The workspace OpenCode signed in to has no OpenCode Go plan.");
            return;
        }
        response.EnsureSuccessStatusCode();
        using var doc = await JsonDocument.ParseAsync(await response.Content.ReadAsStreamAsync(ct), cancellationToken: ct);
        var quotas = OpenCodeUsage.Allowance(doc.RootElement, out bool limited);
        if (quotas.Count == 0) throw new InvalidDataException();
        snapshot.Quotas = quotas;
        Connected(snapshot, "OpenCode Go", now);
        if (limited) snapshot.Status = Loc.T("已达到 OpenCode Go 的用量上限，重置前请求会被拒绝", "The OpenCode Go limit is reached; requests are refused until it resets.");
    }
    private static HttpRequestMessage Bearer(HttpMethod method, string uri, string token)
    {
        var request = new HttpRequestMessage(method, uri);
        request.Headers.Authorization = new AuthenticationHeaderValue("Bearer", token);
        request.Headers.Accept.Add(new MediaTypeWithQualityHeaderValue("application/json"));
        request.Headers.UserAgent.ParseAdd("BrimDeck/0.1");
        return request;
    }
    private static StringContent JsonBody(object body) => new(JsonSerializer.Serialize(body), Encoding.UTF8, "application/json");
    private static async Task<JsonDocument> LocalCall(HttpClient client, LocalEndpoint endpoint, string method, object body, CancellationToken ct)
    {
        using var request = new HttpRequestMessage(HttpMethod.Post, $"{endpoint.Scheme}://127.0.0.1:{endpoint.Port}/exa.language_server_pb.LanguageServerService/{method}") { Content = JsonBody(body) };
        request.Headers.TryAddWithoutValidation("x-codeium-csrf-token", endpoint.Token);
        request.Headers.TryAddWithoutValidation("Connect-Protocol-Version", "1");
        return await SendAsync(client, request, ct);
    }
    private static async Task<JsonDocument> SendAsync(HttpClient client, HttpRequestMessage request, CancellationToken ct)
    {
        using var response = await client.SendAsync(request, ct);
        if (response.StatusCode == HttpStatusCode.TooManyRequests) throw RateLimitedException.From(response);
        response.EnsureSuccessStatusCode();
        using var stream = await response.Content.ReadAsStreamAsync(ct);
        return await JsonDocument.ParseAsync(stream, cancellationToken: ct);
    }
    private static JsonDocument? ReadJson(string path) => SharedFile.ReadJson(path);
    private static void Connected(ProviderSnapshot snapshot, string source, DateTimeOffset now)
    { snapshot.LiveQuota = true; snapshot.QuotaTime = now; snapshot.Source = source; snapshot.Status = Loc.T("已连接", "Connected"); snapshot.StatusLabel = Loc.T("已连接", "Connected"); }

    public void Dispose()
    {
        _antigravityHttp?.Dispose();
        if (http is null) _http.Dispose();
    }
}
