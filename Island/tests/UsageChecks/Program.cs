using BrimDeck.Core;
using UsageChecks;

ImmersionChecks.Run();
if (args is ["--immersion-only"]) return;

// Local fixture tree only. Do not discover live sources, use the real desktop bridge or start the WPF host.
var now = new DateTimeOffset(2024, 3, 31, 12, 0, 0, TimeSpan.Zero);
DeckTime.Use("UTC");
string root = Path.GetFullPath(Path.Combine(AppContext.BaseDirectory, "usage-check-" + Guid.NewGuid().ToString("N")));
var own = Directory.CreateDirectory(Path.Combine(root, "island")).FullName;
DataHome.UseDefault(own);
var codex = Directory.CreateDirectory(Path.Combine(root, "fixture-codex")).FullName;
var session = Directory.CreateDirectory(Path.Combine(codex, "sessions")).FullName;
var archive = Directory.CreateDirectory(Path.Combine(codex, "archived_sessions")).FullName;
var ag = Directory.CreateDirectory(Path.Combine(root, "fixture-ag")).FullName;
var oc = Directory.CreateDirectory(Path.Combine(root, "fixture-oc")).FullName;
var agDb = Path.Combine(ag, "a.db");
var ocDb = Path.Combine(oc, "b.db");
File.WriteAllBytes(agDb, [1]);
File.WriteAllBytes(ocDb, [2]);
var paths = new DataLocations(codex, [ag], oc, ocDb);
var desktop = new FixtureDesktop(ocDb, agDb, now);
var mock = new FixtureHttp();
using var http = new HttpClient(mock);
using var source = new UsageService(desktop, paths, http, () => now);
var today = now.Date;
var ids = new HashSet<ProviderId> { ProviderId.Codex };
var settings = new DeckSettings { UsagePage = true, Apps = [Entry(ProviderId.Codex)] };
int checks = 0;
static AppEntry Entry(ProviderId id) => new() { QuotaSource = id, UsageSource = id, Enabled = true };
void Check(bool ok, string name)
{
    if (!ok) throw new InvalidOperationException("Failed: " + name);
    checks++;
}
async Task<ProviderSnapshot> Read(DateTime? start = null) =>
    (await source.RefreshAsync(settings, usageStart: start)).Single(s => s.Id == ProviderId.Codex);

Check(!settings.LiveQuotaEnabled(ProviderId.Codex), "account requests disabled by default");
string log = Path.Combine(session, "current.jsonl");
string auth = Path.Combine(codex, "auth.json");
string fakeAuth = "{\"tokens\":{\"access_token\":\"" + FixtureHttp.FakeToken + "\"}}";
File.WriteAllText(auth, fakeAuth); // present even during the initial offline reads
string first = Logs.Event(now.AddMinutes(-5), 1370);
string repeated = Logs.Event(now.AddMinutes(-4), 1370);
const string irrelevant = "{\"type\":\"message\",\"payload\":\"fixture-message-ignored\"}\n";
File.WriteAllText(log, Logs.Context + first + repeated + irrelevant);
var initial = await Read();
Check(initial.UsageAvailable && initial.UsageComplete && initial.Entries.Count == 1, "repeated cumulative counters");
var one = initial.Entries.Single();
Check(one.Model == Logs.Model && one.Input == 200 && one.Output == 50 && one.CacheRead == 1100 &&
      one.CacheWrite == 20 && one.Total == 1370, "cached input and reasoning not double-counted");
Check(!initial.LiveQuota && initial.Quotas.Count == 2 &&
      initial.Quotas.Single(q => q.Minutes == 300).Remaining == 72.5 &&
      initial.Quotas.Single(q => q.Minutes == 10080).Remaining == 29, "local remaining quota pair");
File.AppendAllText(log, Logs.Event(now.AddMinutes(-3), 2740));
var next = await Read();
Check(initial.Entries.Count == 1 && next.Entries.Count == 2 && next.Entries.Sum(t => t.Total) == 2740, "incremental append and immutable previous round");
var unchanged = await Read();
Check(unchanged.Entries.Count == 2 && ReferenceEquals(next.Entries, unchanged.Entries),
    "unchanged, already-normalized history reuses the published list");
File.WriteAllText(Path.Combine(archive, "fork.jsonl"), Logs.Context + first);
Check((await Read()).Entries.Count == 2, "archived fork deduplication");

// Independent legacy key formula. Preserve all 128 digest bits, the original
// timestamp precision and offset, even when two offsets denote the same instant.
static string LegacyKey(string record)
{
    using var parsed = System.Text.Json.JsonDocument.Parse(record);
    var timestamp = parsed.RootElement.GetProperty("timestamp").GetDateTimeOffset();
    var fields = parsed.RootElement.GetProperty("payload").GetProperty("info");
    var raw = fields.GetProperty("total_token_usage").GetRawText() + ":" + fields.GetProperty("last_token_usage").GetRawText();
    var bytes = System.Security.Cryptography.SHA256.HashData(System.Text.Encoding.UTF8.GetBytes(raw));
    return $"codex:{timestamp:O}:{Convert.ToHexString(bytes.AsSpan(0, 16))}";
}
Check(one.Key == LegacyKey(first), "Codex public key matches legacy text");
var copy = new TokenEntry(one.Key, one.Time, one.Model, one.Input, one.CacheRead, one.CacheWrite, one.CacheWriteHour, one.Output);
Check(copy == one && copy.GetHashCode() == one.GetHashCode() && (one with { Key = one.Key }) == one,
    "Codex public construction and copying preserve equality");
Check((one with { Time = now }).Key == one.Key && (one with { Key = "ag:fixture" }).Key == "ag:fixture" &&
    (one with { Key = one.Key + "!" }).Key == one.Key + "!", "independent key and time, opaque keys retained");
var keyRoot = Path.Combine(root, "key-history");
var keyFolder = Directory.CreateDirectory(Path.Combine(keyRoot, "sessions")).FullName;
var keyFile = Path.Combine(keyFolder, "partial.jsonl");
var offsetTime = now.AddHours(-1).AddTicks(1234567).ToOffset(TimeSpan.FromMinutes(345));
var positive = Logs.Event(offsetTime, 1370);
var negative = Logs.Event(offsetTime.ToOffset(TimeSpan.FromMinutes(-210)), 1370);
var otherDigest = Logs.Event(offsetTime, 1371);
var keyReader = new LogReader();
File.WriteAllText(keyFile, Logs.Context + positive);
var previousKeys = keyReader.Read(ProviderId.Codex, keyRoot, now);
File.AppendAllText(keyFile, otherDigest);
File.WriteAllText(Path.Combine(keyFolder, "other.jsonl"), Logs.Context + negative);
File.WriteAllText(Path.Combine(keyFolder, "copy.jsonl"), Logs.Context + positive);
var keyRound = keyReader.Read(ProviderId.Codex, keyRoot, now);
Check(keyRound.Entries.Count == 3 && keyRound.Entries.Select(t => t.Key).ToHashSet().SetEquals(
    new[] { LegacyKey(positive), LegacyKey(negative), LegacyKey(otherDigest) }), "offset-aware identity, differing digest and identical fork");
Check(previousKeys.Entries.Single().Key == LegacyKey(positive), "merging a changed log preserves previous key and snapshot");

// March 31, including the leap day before the month. A 30-day initial load cannot cover March 1.
var days = new[] { 31, 30, 29, 7, 6 };
string history = Logs.Context + string.Concat(days.Select((day, i) => Logs.Event(now.AddDays(-day), (i + 1) * 1370)));
File.WriteAllText(Path.Combine(archive, "history.jsonl"), history);
var recent = await Read();
var month = new UsageDateRange(new DateTime(2024, 3, 1), today);
var custom = new UsageDateRange(new DateTime(2024, 2, 29), new DateTime(2024, 3, 1));
Check(recent.Entries.Count == 5 && ModelUsage.Filter([recent], ids, month).IncompleteProviders.Contains(ProviderId.Codex),
      "30-day read marks an incomplete 31-day month");
var extended = await Read(month.Start);
var fullMonth = ModelUsage.Filter([extended], ids, month);
Check(fullMonth.Entries.Count == 6 && fullMonth.IncompleteProviders.Count == 0, "month-to-date includes the first day");
var full = await Read(custom.Start);
Check(full.Entries.Count == 7 && full.UsageStart == custom.Start, "expanding history rereads earlier records");
Check(ModelUsage.Filter([full], ids, custom).Entries.Count == 2, "custom interval includes leap day and both endpoints");
foreach (var (daysBack, count) in new[] { (1, 2), (7, 3), (30, 5) })
{
    var result = ModelUsage.Filter([full], ids, UsageDateRange.Recent(daysBack, today));
    Check(result.Rows.Count == 1 && result.Entries.Sum(t => t.Total) == count * 1370, $"recent {daysBack}-day history");
}

// Both native database readers are faked. No query opens SQLite, fetches credentials or starts an endpoint.
settings.Apps.Add(Entry(ProviderId.OpenCode));
settings.Apps.Add(Entry(ProviderId.Antigravity));
var mixed = await source.RefreshAsync(settings);
var open = mixed.Single(s => s.Id == ProviderId.OpenCode);
var gravity = mixed.Single(s => s.Id == ProviderId.Antigravity);
Check(open.UsageAvailable && open.UsageComplete && open.Entries.Count == 1 &&
      open.Entries[0] is { Model: "oc-new", Total: 160, Output: 36, CacheRead: 20, CacheWrite: 4 },
      "OpenCode table precedence, reasoning and cache");
Check(gravity.UsageAvailable && gravity.UsageComplete && gravity.Entries.Count == 1 &&
      gravity.Entries[0] is { Input: 42, Output: 17, CacheRead: 8, CacheWrite: 3, Total: 70 },
      "Antigravity binary step parsing and deduplication");
Check(desktop.Tables == 2 && desktop.Blobs == 1 && desktop.Discovery == 0 && desktop.Unexpected == 0,
      "offline access limited to the intended history tables");
Check(ModelUsage.Filter(mixed, new HashSet<ProviderId> { ProviderId.OpenCode, ProviderId.Antigravity },
      UsageDateRange.Recent(1, today)).Entries.Sum(e => e.Total) == 230, "provider selection");
Check(mock.Calls == 0, "no HTTP while account access is off");

// Both compact rings and expanded columns use a quota selection independent of local history.
var preferences = new SettingsStore(Path.Combine(root, "quota-settings"));
var defaults = preferences.Load();
ProviderId[] usual = [ProviderId.Codex, ProviderId.Antigravity];
Check(defaults.QuotaApps.Select(app => app.Id).SequenceEqual(usual) && defaults.Apps.All(a => !a.LiveQuota) &&
      defaults.QuotaRingRemaining && !defaults.ShowOpenCodeQuota, "two default quota sources, account access off");
var missing = DashboardUsage.Columns(defaults, [open]);
Check(missing.Select(col => col.Quota.Id).SequenceEqual(usual) && missing.All(col => col.Quota.Metrics.Count == 0),
      "an available OpenCode reading never replaces a missing quota");
Check(defaults.StatisticsProviders.SequenceEqual(usual) && defaults.RequiredProviders.SetEquals(usual),
      "default history and quota exclude OpenCode");
defaults.SetEnabled(ProviderId.OpenCode, true);
Check(DashboardUsage.Statistics(defaults, mixed).Single(row => row.Id == ProviderId.OpenCode).Entries.Count == 1,
      "history remains available for a hidden quota");
defaults.SetEnabled(ProviderId.Antigravity, false);
var old = System.Text.Json.Nodes.JsonNode.Parse(preferences.Serialize(defaults))!.AsObject();
old.Remove("ShowOpenCodeQuota");
old["LumaUsageVersion"] = 1;
old["LiveAccountQuota"] = true;
foreach (var entry in old["Apps"]!.AsArray()) entry!.AsObject().Remove("LiveQuota");
preferences.Write(old.ToJsonString());
var upgraded = preferences.Load();
Check(upgraded.QuotaApps.Select(app => app.Id).SequenceEqual([ProviderId.Codex]) && upgraded.Enabled(ProviderId.OpenCode),
      "preference upgrade keeps disabled sources and does not opt into extra quotas");
upgraded.SetEnabled(ProviderId.Codex, false);
Check(upgraded.LiveQuotaEnabled(ProviderId.Codex) && !upgraded.LiveQuotaEnabled(ProviderId.Antigravity) &&
      !upgraded.LiveQuotaEnabled(ProviderId.OpenCode), "v1 migrates only previously live sources");
upgraded.SetLiveQuota(ProviderId.OpenCode, true);
var historyOnly = await source.RefreshAsync(upgraded);
Check(upgraded.QuotaApps.Count == 0 && historyOnly.Single().Id == ProviderId.OpenCode &&
      historyOnly.Single().UsageAvailable && desktop.Unexpected == 0 && mock.Calls == 0 && desktop.Discovery == 0,
      "a history-only provider never opens credentials or sends requests");
upgraded.SetLiveQuota(ProviderId.OpenCode, false);
upgraded.ShowOpenCodeQuota = true;
preferences.Save(upgraded);
var chosen = preferences.Load();
Check(chosen.QuotaApps.Single().Id == ProviderId.OpenCode && DashboardUsage.Columns(chosen, mixed).Single().Quota.Id == ProviderId.OpenCode &&
      !chosen.LiveQuotaEnabled(ProviderId.OpenCode), "explicit OpenCode display selection survives restart without granting account access");

foreach (var entry in old["Apps"]!.AsArray()) entry!["Enabled"] = true;
preferences.Write(old.ToJsonString());
var previousDefault = preferences.Load();
Check(previousDefault.StatisticsProviders.SequenceEqual(usual) && usual.All(previousDefault.LiveQuotaEnabled) &&
      !previousDefault.LiveQuotaEnabled(ProviderId.OpenCode), "v1 three default histories become two with original live permissions");
old["ShowOpenCodeQuota"] = true;
preferences.Write(old.ToJsonString());
Check(preferences.Load().LiveQuotaEnabled(ProviderId.OpenCode), "explicit v1 OpenCode quota is preserved");
old["LiveAccountQuota"] = false;
preferences.Write(old.ToJsonString());
Check(preferences.Load().Apps.All(a => !a.LiveQuota), "a disabled shared switch grants nothing");
settings.Apps = [Entry(ProviderId.Codex), Entry(ProviderId.Antigravity)];
settings.SetLiveQuota(ProviderId.Codex, true);
var live = await Read();
Check(mock.Calls == 1 && mock.Codex == 1 && live.LiveQuota &&
      live.Quotas.Single(q => q.Minutes == 300).Remaining == 78 &&
      live.Quotas.Single(q => q.Minutes == 10080).Remaining == 57, "mocked account quota overrides local snapshot");
Check(live.Entries.Count == recent.Entries.Count && File.ReadAllText(auth) == fakeAuth, "history retained and synthetic login unchanged");
Check(desktop.Discovery == 0, "Codex live on its own never calls agy");
settings.SetLiveQuota(ProviderId.Codex, false);
settings.Apps = [Entry(ProviderId.Codex)];
var offline = await Read();
Check(mock.Calls == 1 && !offline.LiveQuota && offline.Quotas.Single(q => q.Minutes == 300).Remaining == 72.5,
      "disabling live quota returns to local-only data");

// The price book, any persisted summaries and the fixture logs are under distinct test-owned directories.
using var prices = new Pricing(own, http, () => now);
Check(prices.ModelCount > 50, "bundled offline price catalog");
await prices.RefreshAsync();
Check(mock.Calls == 1, "automatic price refresh is offline");
Check(prices.TrySetManual(Logs.Model, new TokenPrices(.000002m, .000009m, .0000002m, .000004m, .000005m), false, out _),
      "set isolated manual prices");
const decimal unit = .00115m; // 200 input, 50 output, 1,100 cache read and 20 cache write
Check(prices.Estimate(one) == unit, "per-category price arithmetic");
var costs = prices.Summarize(fullMonth.Entries);
Check(costs.Amount == 6 * unit && costs.Estimated == 6 && costs.Unpriced == 0, "month price summary");
var unknown = prices.Summarize([one with { Model = "fixture-unknown-no-price", ReportedCostUsd = 12m }]);
Check(unknown.Amount == 0 && unknown.Unpriced == 1, "no invented price for an unknown model");
var trend = UsageTrend.Points(full.Entries, month, false, items => prices.Summarize(items), now.DateTime);
Check(trend.Count == 31 && trend.First().Tokens == 1370 && trend.Last().Tokens == 2740 &&
      trend[3].Tokens == 0 && trend.Sum(p => p.Cost) == 6 * unit, "daily chart includes empty days");
var hourly = UsageTrend.Points(full.Entries, UsageDateRange.Recent(1, today), true, items => prices.Summarize(items), now.DateTime);
Check(hourly.Count == 13 && hourly[11].Tokens == 2740 && hourly[12].Tokens == 0, "hourly trend stops at current hour");

var cacheFile = Path.Combine(own, UsageLastSeen.FileName);
var cache = new UsageLastSeen(cacheFile, () => now);
cache.Save([full], settings);
var saved = cache.Load(settings).Single();
Check(saved.LastSeenAt != null && !saved.LiveQuota && saved.Entries.Sum(e => e.Total) == full.Entries.Sum(e => e.Total) &&
      prices.Summarize(saved.Entries).Amount == prices.Summarize(full.Entries).Amount, "restored daily totals marked stale");
// Restoration must keep independent billing groups and all token categories.
var summary = new UsageLastSeen(Path.Combine(own, "summary-check.json"), () => now);
var grouped = new ProviderSnapshot(ProviderId.Codex)
{
    UsageAvailable = true, UsageComplete = true, UsageStart = today.AddDays(-2),
    Entries = [
        one with { CacheWriteHour = 5, ReportedCostUsd = 1.1m },
        one with { CacheWriteHour = 2, ReportedCostUsd = 2.2m },
        one with { Fast = true }, one with { PriceModel = "test/alternate" },
        one with { ReportedCostUsd = 0m, FittedCost = true }, one,
        one with { Time = one.Time.AddDays(-1) }
    ]
};
summary.Save([grouped], settings);
var restoredDays = summary.Load(settings).Single().Entries;
var paid = restoredDays.Single(e => e.ReportedCostUsd == 3.3m);
Check(restoredDays.Count == 6 && paid.CacheWriteHour == 7 && paid.Output == 2 * one.Output &&
      paid.Input == 2 * one.Input && paid.CacheWrite == 2 * one.CacheWrite && paid.CacheRead == 2 * one.CacheRead &&
      restoredDays.Count(e => e.Fast) == 1 && restoredDays.Count(e => e.FittedCost && e.ReportedCostUsd == 0m) == 1 &&
      restoredDays.Count(e => e.PriceModel == "test/alternate") == 1 && restoredDays.Count(e => e.ReportedCostUsd is null) == 4,
      "daily summary retains days, billing variants, reported zero and cache buckets");
string json = File.ReadAllText(cacheFile);
Check(!json.Contains(FixtureHttp.FakeToken) && !json.Contains("fixture-message-ignored") && !json.Contains("current.jsonl"),
      "aggregate cache contains no fixture credentials, messages or path");
Check(new UsageLastSeen(cacheFile, () => now.AddHours(25)).Load(settings).Count == 0, "old summary expires");
await prices.RefreshAsync(force: true);
Check(mock.Catalog == 1 && mock.Other == 0 && mock.Codex == 1 &&
      prices.Estimate(one with { Model = "fixture/synthetic-model" }) == unit, "explicit anonymous public-catalog refresh only");
Check(File.ReadAllText(auth) == fakeAuth && File.ReadAllText(log) == Logs.Context + first + repeated + irrelevant + Logs.Event(now.AddMinutes(-3), 2740)
      && File.ReadAllBytes(agDb).SequenceEqual(new byte[] { 1 }) && File.ReadAllBytes(ocDb).SequenceEqual(new byte[] { 2 }),
      "fixture inputs unchanged");
Check(File.Exists(Path.Combine(own, "manual-model-prices.json")) && File.Exists(Path.Combine(own, "model-prices.json")),
      "private price persistence");
// agy CLI 1.6 JSON shape with synthetic, independently chosen window values.
const string report = """
{"status":"SUCCESS","response":"ignored","command":{"name":"usage","data":{"groups":[
  {"name":"Gemini Models","buckets":[
    {"id":"gemini-weekly","window":"weekly","remaining_fraction":0,"reset_time":"2024-04-05T12:00:00Z"},
    {"id":"gemini-5h","window":"5h","remaining_fraction":0.725,"reset_time":"2024-03-31T13:00:00Z"},
    {"id":"bad","remaining_fraction":1.1},{"id":"missing"},{"id":"badtime","remaining_fraction":1,"reset_time":"bad"}]},
  {"name":"Claude and GPT models","buckets":[{"id":"3p-5h","window":"5h","remaining_fraction":1}]}
]}}}
""";
Check(QuotaParser.AntigravityCli(report.Replace("SUCCESS", "success")).Count == 3 &&
      QuotaParser.AntigravityCli(report.Replace("SUCCESS", "ERROR")).Count == 0, "CLI status success or error");
var agSettings = preferences.Load();
agSettings.SetEnabled(ProviderId.OpenCode, false);
agSettings.SetLiveQuota(ProviderId.Antigravity, true);
preferences.Save(agSettings);
agSettings = preferences.Load();
Check(agSettings.LiveQuotaEnabled(ProviderId.Antigravity) && !agSettings.LiveQuotaEnabled(ProviderId.Codex) &&
      !File.ReadAllText(preferences.FilePath).Contains("LiveAccountQuota"), "independent settings round-trip");
desktop.Cli = AntigravityUsage.ClassifyCliOutput(0, report, "");
async Task<ProviderSnapshot> ReadCli() => (await source.RefreshAsync(agSettings)).Single(r => r.Id == ProviderId.Antigravity);
var cli = await ReadCli();
Check(cli.LiveQuota && cli.Source == "Antigravity CLI" && cli.Quotas.Count == 3 && desktop.Discovery == 1 &&
      mock.Codex == 1 && cli.UsageAvailable && cli.Entries.Count > 0, "only agy invoked, local history intact");
Check(cli.Quotas[0].Remaining == 0 && cli.Quotas[0].Minutes == 10080 && cli.Quotas[1].Remaining == 72.5 &&
      cli.Quotas[1].Minutes == 300 && cli.Quotas[1].ResetAt == now.AddHours(1) && cli.Quotas[2].Remaining == 100 && cli.Quotas[2].ResetAt is null,
      "CLI reset, windows, fractional precision and remaining range");
Check(AntigravityUsage.ClassifyCliOutput(0, "{}", "").Status == AntigravityCliStatus.Failed &&
      AntigravityUsage.ClassifyCliOutput(1, report, "please sign in").Status == AntigravityCliStatus.AuthRequired &&
      AntigravityUsage.ClassifyCliOutput(0, "invalid", "connection refused").Status == AntigravityCliStatus.NetworkUnavailable,
      "malformed input and nonzero exit never grant a live reading");
var cliCacheFile = Path.Combine(own,"cli-summary.json");
var cliStore = new UsageLastSeen(cliCacheFile, () => now);
cliStore.Save([cli], agSettings);
Check(cliStore.Load(agSettings).Single().Metrics.Count == 3, "current CLI cache restored");
agSettings.SetLiveQuota(ProviderId.Antigravity, false);
Check(cliStore.Load(agSettings).Single().Metrics.Count == 0, "switched-off CLI cache suppressed");
agSettings.SetLiveQuota(ProviderId.Antigravity, true);
var stored = System.Text.Json.Nodes.JsonNode.Parse(File.ReadAllText(cliCacheFile))!;
stored["Providers"]![0]!["AntigravityCli"] = false;
File.WriteAllText(cliCacheFile, stored.ToJsonString());
Check(new UsageLastSeen(cliCacheFile, () => now).Load(agSettings).Single().Metrics.Count == 0,
      "pre-CLI internal quotas never restored");
desktop.Cli = new(AntigravityCliStatus.TimedOut);
var stale = await ReadCli();
Check(stale.IsStale && !stale.LiveQuota && stale.QuotaTime == now, "timeout labels last successful reading");
foreach (var status in new[] { AntigravityCliStatus.NotInstalled, AntigravityCliStatus.AuthRequired, AntigravityCliStatus.Failed })
{
    desktop.Cli = new(status);
    var failedCli = await ReadCli();
    cliStore.Save([failedCli], agSettings);
    Check(cliStore.Load(agSettings).All(s => s.Metrics.Count == 0), "no retained quota on " + status);
    Check(!failedCli.LiveQuota && failedCli.Metrics.Count == 0 && failedCli.UsageAvailable &&
          failedCli.Status.Contains("CLI") && mock.Codex == 1, "no fallback or lost history on " + status);
}
agSettings.SetLiveQuota(ProviderId.Antigravity, false);
var cliOff = await ReadCli();
Check(cliOff.UsageAvailable && !cliOff.LiveQuota && cliOff.Metrics.Count == 0 && desktop.Discovery == 5,
      "live off preserves local history without invoking agy");
Console.WriteLine($"PASS  {checks} synthetic checks. Local-only reads, isolated writes, in-memory HTTP and SQLite substitutes.");
