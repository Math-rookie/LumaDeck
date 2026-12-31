// BrimDeck Lite | adapted from BrimDeck v1.4.4 for personal use.
using System.Buffers;
using System.Buffers.Binary;
using System.Globalization;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text.Json;

namespace BrimDeck.Core;

public sealed partial class LogReader
{
    // Session logs only grow at the end. Each file remembers where its last complete line ended, together with the
    // Codex parser's running state, so a refresh parses only the lines written since. A shorter or rewritten file,
    // or an earlier start date, is parsed again from the beginning; a later start date drops the entries before it.
    private sealed class CacheItem(DateTimeOffset cutoff)
    {
        public DateTimeOffset Cutoff = cutoff;
        public long Length, Offset;
        public DateTime Modified;
        public readonly List<TokenEntry> Entries = [];
        // Only the latest reading of each file is needed. A reusable UTF-8 copy
        // avoids cloning the entire JSON object graph on each token event.
        public byte[] Quota = [];
        public DateTimeOffset? QuotaTime;
        public int Errors;
        public string Model = "unknown";
        public byte[] LastTotal = [];
        // Codex: whether the thread's latest settings asked for fast mode.
        public bool Fast;
    }
    // Claude, CodeAgent and Codex read different folders; each keeps only the files its latest read visited.
    private readonly Dictionary<ProviderId, Dictionary<string, CacheItem>> _caches = [];
    // The merged entries of the latest read, kept while no file changed and the start date stayed: most refreshes find nothing new.
    // Next is the earliest record left out for being in the future, which joins once its time has come.
    private readonly Dictionary<ProviderId, (DateTimeOffset Cutoff, DateTimeOffset? Next, List<TokenEntry> Entries)> _merged = [];
    // A line longer than this (a huge tool result) is skipped and counted as unreadable instead of growing the buffer without end.
    public const int DefaultMaxLine = 32 << 20;
    private const int Chunk = 64 << 10;
    private readonly int _maxLine;

    public LogReader(int maxLine = DefaultMaxLine) => _maxLine = Math.Max(1024, maxLine);

    internal void Remove(ProviderId id) { _caches.Remove(id); _merged.Remove(id); }
    internal void Clear() { _caches.Clear(); _merged.Clear(); }

    public ProviderSnapshot Read(ProviderId id, string root, DateTimeOffset now, DateTime? startDate = null) => Read(id, [root], now, startDate);

    // roots are data folders of the same tool; place names where they are, for the note shown with the statistics.
    public ProviderSnapshot Read(ProviderId id, IReadOnlyList<string> roots, DateTimeOffset now, DateTime? startDate = null, string? place = null)
        => ReadLogs(id, roots, now, startDate, place);


    private ProviderSnapshot ReadLogs(ProviderId id, IReadOnlyList<string> roots, DateTimeOffset now, DateTime? startDate, string? place)
    {
        var result = new ProviderSnapshot(id);
        var cutoff = DeckTime.Moment(startDate?.Date ?? now.Wall().Date.AddDays(-29));
        result.UsageStart = cutoff.Wall().Date;
        var folders = id == ProviderId.Pi ? new[] { "" } : id == ProviderId.Codex ? new[] { "sessions", "archived_sessions" } : new[] { "projects" };
        if (!_caches.TryGetValue(id, out var cache)) _caches[id] = cache = new(StringComparer.OrdinalIgnoreCase);
        var visited = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        bool changed = !_merged.TryGetValue(id, out var merged) || merged.Cutoff != cutoff || merged.Next <= now;
        List<TokenEntry>? appended = null;
        int count = 0, errors = 0;
        var scratch = new AppendedLines.Scratch();
        byte[]? latestQuota = null;
        var options = new EnumerationOptions { RecurseSubdirectories = true, IgnoreInaccessible = true, AttributesToSkip = FileAttributes.ReparsePoint };
        foreach (var folder in roots.SelectMany(dataRoot => folders.Select(name => Path.Combine(dataRoot, name))))
        {
            if (!Directory.Exists(folder)) continue;
            result.UsageAvailable = true;
            // The enumeration already carries each file's size and time, so no file is asked for them again.
            // Codex compresses older sessions to .jsonl.zst; their records count as those of any other session.
            var files = id == ProviderId.Codex
                ? new DirectoryInfo(folder).EnumerateFiles("*.jsonl*", options).Where(f => f.Name.EndsWith(".jsonl", StringComparison.OrdinalIgnoreCase) || IsCompressed(f.Name))
                : new DirectoryInfo(folder).EnumerateFiles("*.jsonl", options);
            foreach (var info in files)
            {
                string file = info.FullName;
                try
                {
                    if (info.LastWriteTimeUtc < cutoff.UtcDateTime) continue;
                    visited.Add(file);
                    bool known = cache.TryGetValue(file, out var cached);
                    // A compressed file cannot be read from where its last read ended, so any change reads it again from its start.
                    if (cached is null || cutoff < cached.Cutoff || info.Length < cached.Length ||
                        info.Length == cached.Length && info.LastWriteTimeUtc != cached.Modified ||
                        IsCompressed(file) && info.Length != cached.Length)
                    {
                        changed |= known;
                        cache[file] = cached = new CacheItem(cutoff);
                    }
                    else if (cached.Cutoff < cutoff) { cached.Entries.RemoveAll(entry => entry.Time < cutoff); cached.Cutoff = cutoff; }
                    if (info.Length != cached.Length || info.LastWriteTimeUtc != cached.Modified)
                    {
                        int start = cached.Entries.Count;
                        var last = start == 0 ? null : cached.Entries[^1];
                        Parse(file, id, cached, info, scratch);
                        // A tool output or quota-only event changes the file, but not its token history.
                        // A streaming reply can replace the last entry in place.
                        if (last is not null && !ReferenceEquals(last, cached.Entries[start - 1])) changed = true;
                        if (!changed && cached.Entries.Count > start)
                        {
                            // Codex keys include the timestamp. Strictly newer records cannot replace
                            // older keys, so merge just the tail. Forks and out-of-order writes take
                            // the full deduplication path below, as do providers with untimed keys.
                            if (id != ProviderId.Codex) changed = true;
                            else for (int i = start; i < cached.Entries.Count; i++)
                            {
                                var entry = cached.Entries[i];
                                if (entry.Total <= 0 || entry.Time < cutoff) continue;
                                if (entry.Time > now || merged.Entries.Count > 0 && entry.Time <= merged.Entries[^1].Time)
                                { changed = true; break; }
                                (appended ??= []).Add(entry);
                            }
                        }
                    }
                    count++; errors += cached.Errors;
                    if (cached.QuotaTime is { } time && (result.QuotaTime is null || time > result.QuotaTime))
                    { result.QuotaTime = time; latestQuota = cached.Quota; }
                }
                catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or ZstdSharp.ZstdException) { errors++; changed |= cache.Remove(file); }
            }
        }
        foreach (var gone in cache.Keys.Where(file => !visited.Contains(file)).ToList()) { cache.Remove(gone); changed = true; }
        if (changed)
        {
            var entries = new Dictionary<object, TokenEntry>();
            DateTimeOffset? next = null;
            foreach (var cached in cache.Values)
                foreach (var entry in cached.Entries)
                {
                    if (entry.Time > now && entry.Total > 0 && (next is null || entry.Time < next)) next = entry.Time;
                    if (entry.Time < cutoff || entry.Time > now || entry.Total <= 0) continue;
                    // Streaming Claude records can repeat an id across files; keep its most complete usage.
                    if (!entries.TryGetValue(entry.Identity, out var old) || entry.Total >= old.Total) entries[entry.Identity] = entry;
                }
            _merged[id] = merged = (cutoff, next, entries.Values.OrderBy(x => x.Time).ToList());
        }
        else if (appended is not null)
        {
            // Published lists belong to the previous snapshots. Never extend them in place.
            var tail = new Dictionary<object, TokenEntry>();
            foreach (var entry in appended)
                if (!tail.TryGetValue(entry.Identity, out var old) || entry.Total >= old.Total) tail[entry.Identity] = entry;
            var entries = new List<TokenEntry>(merged.Entries.Count + tail.Count);
            entries.AddRange(merged.Entries);
            entries.AddRange(tail.Values.OrderBy(entry => entry.Time));
            _merged[id] = merged = (cutoff, merged.Next, entries);
        }
        result.Entries = merged.Entries;
        var where = place ?? Loc.T("本机", "This PC");
        result.UsageNote = result.UsageAvailable ? Loc.T($"{where} {cutoff.Wall():yyyy-MM-dd} 起 · {count} 个记录文件", $"{where} since {cutoff.Wall():yyyy-MM-dd} · " + Loc.Count(count, "record file", "record files"))
            : Loc.T("未找到本机会话记录。", "No local session records were found.");
        result.UsageComplete = errors == 0;
        if (errors > 0) result.UsageNote += Loc.T($" · {errors} 处记录未能读取", " · " + Loc.Count(errors, "record", "records") + " could not be read");
        if (latestQuota is not null)
        {
            using var document = JsonDocument.Parse(latestQuota);
            result.Quotas = QuotaParser.Codex(document.RootElement, result.QuotaTime ?? now, false);
            result.Plan = document.RootElement.Get("plan_type").Text();
            result.Source = Loc.T("本地配额快照", "Local quota snapshot");
            result.Status = Loc.T("本地记录", "Local records");
        }
        return result;
    }

    private static bool IsCompressed(string file) => file.EndsWith(".jsonl.zst", StringComparison.OrdinalIgnoreCase);

    // Reads the complete lines after the remembered offset (AppendedLines). Of the lines over the limit, only one that held
    // usage counts as unreadable; others, such as a large tool result or an attached file, are dropped quietly.
    private void Parse(string file, ProviderId id, CacheItem item, FileInfo info, AppendedLines.Scratch scratch)
    {
        var keys = CodexKeys;
        using var raw = SharedFile.Open(file);
        using var stream = IsCompressed(file) ? new ZstdSharp.DecompressionStream(raw) : (Stream)raw;
        AppendedLines.Read(stream, ref item.Offset, Chunk, _maxLine, keys, line => ParseLine(line, id, item, keys), () => item.Errors++, scratch);
        item.Length = info.Length; item.Modified = info.LastWriteTimeUtc;
        // Trimming to the exact count doubles and then shrinks a long session's entire
        // backing array again on its very next append. Leave a small amount of headroom.
        if (item.Entries.Capacity > item.Entries.Count + 64)
            item.Entries.Capacity = item.Entries.Count + 32;
    }

    // ParseLine reads only lines with one of the provider's own keys so unrelated large lines (e.g. Codex tool outputs mentioning "usage")
    // skip JSON parsing completely.
    // WorkBuddy's replies carry "rawUsage", usually with its own "usage" as well. Qoder names the model chosen for a request only on
    // the prompt that starts it ("businessModelKey").
    private static readonly byte[][] CodexKeys = ["\"token_count\""u8.ToArray(), "\"turn_context\""u8.ToArray(), "\"thread_settings_applied\""u8.ToArray()];
    private static void Add(CacheItem item, TokenEntry entry)
    {
        if (item.Entries.Count > 0 && Equals(item.Entries[^1].Identity, entry.Identity)) { if (entry.Total >= item.Entries[^1].Total) item.Entries[^1] = entry; }
        else item.Entries.Add(entry);
    }

    private static void ParseLine(ReadOnlyMemory<byte> line, ProviderId id, CacheItem item, byte[][] keys)
    {
        if (line.Span.StartsWith((ReadOnlySpan<byte>)[0xEF, 0xBB, 0xBF])) line = line[3..]; // UTF-8 byte order mark
        if (!AppendedLines.Holds(line.Span, keys)) return;
        try
        {
            using var doc = JsonDocument.Parse(line);
            var obj = doc.RootElement;
            var time = obj.Get("timestamp").Date();
            var type = obj.Get("type").Text();
            if (id == ProviderId.Codex)
            {
                var payload = obj.Get("payload");
                if (type == "turn_context") { item.Model = string.Intern(payload.Get("model").Text()); return; }
                // Fast mode is the service tier of the thread's settings, which hold until the next change; "fast" is an older
                // name of "priority". Ultrafast has no price on OpenRouter and stays at the standard price.
                if (payload.Get("type").Text() == "thread_settings_applied")
                { item.Fast = payload.Get("thread_settings").Get("service_tier").Text() is "priority" or "fast"; return; }
                if (type != "event_msg" || payload.Get("type").Text() != "token_count" || time is null) return;
                var limits = payload.Get("rate_limits");
                if (limits.ValueKind == JsonValueKind.Object && (limits.Get("limit_id").Text() is "" or "codex") && (item.QuotaTime is null || time >= item.QuotaTime))
                {
                    var quota = JsonMarshal.GetRawUtf8Value(limits);
                    if (item.Quota.Length != quota.Length) item.Quota = new byte[quota.Length];
                    quota.CopyTo(item.Quota);
                    item.QuotaTime = time;
                }
                var usageInfo = payload.Get("info");
                var cumulative = usageInfo.Get("total_token_usage");
                // Compare exactly the UTF-8 bytes that feed the digest. Reuse the
                // per-file buffer and never retain a slice of the JSON line.
                var identity = cumulative.ValueKind == JsonValueKind.Object ? JsonMarshal.GetRawUtf8Value(cumulative) : default;
                if (!identity.IsEmpty)
                {
                    if (identity.SequenceEqual(item.LastTotal)) return;
                    if (item.LastTotal.Length != identity.Length) item.LastTotal = new byte[identity.Length];
                    identity.CopyTo(item.LastTotal);
                }
                var usage = usageInfo.Get("last_token_usage");
                if (usage.ValueKind != JsonValueKind.Object || time < item.Cutoff) return;
                // input_tokens includes both the cache reads and the cache writes; only the rest is billed as uncached input
                // (developers.openai.com/api/docs/guides/prompt-caching, read 2026-12-18).
                long input = usage.Get("input_tokens").Count(), cached = Math.Min(input, usage.Get("cached_input_tokens").Count());
                var write = Math.Min(input - cached, usage.Get("cache_write_input_tokens").Count());
                var output = usage.Get("output_tokens").Count();
                // Timestamp + cumulative counters deduplicate history copied into a fork. The counters are kept as a digest of their
                // text: the same text gives the same key in every copy, at a tenth of the size.
                Span<byte> digest = stackalloc byte[32];
                HashCodexUsage(identity, JsonMarshal.GetRawUtf8Value(usage), digest);
                Add(item, new(BinaryPrimitives.ReadUInt128BigEndian(digest), time.Value, item.Model, input - cached - write, cached, write, output) { Fast = item.Fast });
            }
        }
        catch (JsonException) { item.Errors++; }
    }

    private static void HashCodexUsage(ReadOnlySpan<byte> cumulative, ReadOnlySpan<byte> usage, Span<byte> digest)
    {
        int total = cumulative.Length + 1 + usage.Length;
        byte[]? rented = total > 512 ? ArrayPool<byte>.Shared.Rent(total) : null;
        try
        {
            Span<byte> buffer = rented is not null ? rented.AsSpan(0, total) : stackalloc byte[total];
            cumulative.CopyTo(buffer);
            buffer[cumulative.Length] = (byte)':';
            usage.CopyTo(buffer[(cumulative.Length + 1)..]);
            SHA256.HashData(buffer, digest);
        }
        finally { if (rented is not null) ArrayPool<byte>.Shared.Return(rented); }
    }
}

public static class QuotaParser
{
    public static List<Quota> Codex(JsonElement root, DateTimeOffset now, bool online)
    {
        var limits = online ? root.Get("rate_limit") : root;
        var result = new List<Quota>();
        foreach (var field in online ? new[] { "primary_window", "secondary_window" } : new[] { "primary", "secondary" })
        {
            var window = limits.Get(field);
            if (window.Get("used_percent").Number() is not { } used) continue;
            int? minutes = online ? (window.Get("limit_window_seconds").Number() is { } seconds ? (int)(seconds / 60) : null) :
                (window.Get("window_minutes").Number() is { } mins ? (int)mins : null);
            var reset = window.Get(online ? "reset_at" : "resets_at").Date();
            if (reset is null && window.Get("reset_after_seconds").Number() is { } after && after is >= 0 and < 31536000) reset = now.AddSeconds(after);
            string label = minutes switch { 300 => "5 小时额度", 10080 => "每周额度", > 0 => $"{minutes} 分钟额度", _ => field.StartsWith("primary") ? "主要额度" : "次要额度" };
            result.Add(new(label, Math.Clamp(used, 0, 100), reset, minutes));
        }
        return result;
    }
    internal static UsageMetric? CodexPersonalLimit(JsonElement root, DateTimeOffset now)
    {
        var limit = root.Get("spend_control").Get("individual_limit");
        var reset = limit.Get("reset_at").Date();
        if (reset is null && limit.Get("reset_after_seconds").Number() is { } after && after is >= 0 and < 31536000)
            reset = now.AddSeconds(after);

        const string id = "codex-personal-limit";
        const string label = "个人预算";
        var unit = limit.Get("unit").Text().ToLowerInvariant();
        static decimal? Amount(JsonElement value) =>
            decimal.TryParse(value.ToString(), NumberStyles.Float, CultureInfo.InvariantCulture, out var number) ? number : null;

        if (unit is "usd" or "credit" or "credits" && Amount(limit.Get("limit")) is > 0 and var total)
        {
            var remaining = Amount(limit.Get("remaining"));
            if (remaining is null && Amount(limit.Get("used")) is >= 0 and var used)
                remaining = total - used;
            if (remaining is { } amount)
                return new(MetricKind.Balance, label)
                {
                    Id = id, Amount = Math.Clamp(amount, 0, total), Total = total, ResetAt = reset,
                    Currency = unit == "usd" ? "USD" : "", Unit = unit == "usd" ? "" : "积分",
                };
        }

        var percent = limit.Get("remaining_percent").Number();
        if (percent is null && limit.Get("used_percent").Number() is { } usedPercent)
            percent = 100 - usedPercent;
        return percent is { } left
            ? new(MetricKind.Percent, label) { Id = id, Percent = 100 - Math.Clamp(left, 0, 100), ResetAt = reset }
            : null;
    }

    public static List<Quota> AntigravityCli(string? report)
    {
        var quotas = new List<Quota>();
        if (string.IsNullOrWhiteSpace(report)) return quotas;
        // agy usage --json emits structured quotas and a human-readable response.
        // Prefer fractional values to avoid rounding, and never interpret token counts as quota.
        string rows;
        try
        {
            using var json = JsonDocument.Parse(report);
            var root = json.RootElement;
            var status = root.Get("status").Text();
            if (status.Length > 0 && !status.Equals("success", StringComparison.OrdinalIgnoreCase) &&
                !status.Equals("ok", StringComparison.OrdinalIgnoreCase)) return quotas;
            var groups = root.Get("command").Get("data").Get("groups");
            if (groups.ValueKind == JsonValueKind.Array)
            {
                foreach (var group in groups.Items())
                    foreach (var bucket in group.Get("buckets").Items())
                    {
                        if (bucket.Get("disabled").ValueKind == JsonValueKind.True ||
                            bucket.Get("remaining_fraction").Number() is not { } left || left is < 0 or > 1) continue;
                        var time = bucket.Get("reset_time");
                        var reset = time.Date();
                        if (reset is null && time.ValueKind is not (JsonValueKind.Null or JsonValueKind.Undefined) &&
                            !(time.ValueKind == JsonValueKind.String && time.Text().Length == 0)) continue;
                        var (label, minutes) = AntigravityBucket(bucket, group.Get("name").Text());
                        if (label.Length > 0) quotas.Add(new(label, 100 - left * 100, reset, minutes));
                    }
                return quotas;
            }
            // Older CLI versions include only tabular rows in the same JSON envelope.
            rows = root.Get("response").Text();
        }
        catch (JsonException) { return quotas; }
        foreach (var line in rows.Split('\n'))
        {
            var fields = line.Split('\t', StringSplitOptions.TrimEntries);
            if (fields.Length != 4 || fields[0].Length == 0 || fields[1].Length == 0 || !fields[2].EndsWith('%')
                || !double.TryParse(fields[2][..^1], System.Globalization.NumberStyles.AllowDecimalPoint,
                    System.Globalization.CultureInfo.InvariantCulture, out var remaining) || !(remaining >= 0 && remaining <= 100)
                || !DateTimeOffset.TryParse(fields[3], System.Globalization.CultureInfo.InvariantCulture,
                    System.Globalization.DateTimeStyles.AssumeUniversal, out var reset)) continue;
            var group = fields[0] switch { "Gemini Models" => "Gemini", "Claude and GPT models" => "Claude", "Gemini 4 Argon" => "Argon", var name => name };
            var (period, minutes) = fields[1].ToLowerInvariant() switch
            {
                var name when name.Contains("weekly") => ("每周", (int?)10080),
                var name when name.Contains("five hour") => ("5 小时", 300),
                var name when name.Contains("daily") => ("每日", 1440),
                _ => (fields[1], null)
            };
            quotas.Add(new($"{group} · {period}", 100 - remaining, reset, minutes));
        }
        return quotas;
    }

    private static (string Label, int? Minutes) AntigravityBucket(JsonElement bucket, string groupName)
    {
        var id = bucket.Get("id").Text();
        var window = bucket.Get("window").Text().ToLowerInvariant();
        if (id.EndsWith("-5h", StringComparison.OrdinalIgnoreCase)) window = "5h";
        if (id.EndsWith("-weekly", StringComparison.OrdinalIgnoreCase)) window = "weekly";
        var (period, minutes) = window switch
        {
            "5h" => ("5 小时", (int?)300),
            "daily" or "1d" => ("每日", 1440),
            "weekly" or "7d" => ("每周", 10080),
            _ => (bucket.Get("name").Text() is { Length: > 0 } name ? name : id, (int?)null)
        };
        var group = id.Contains("argon", StringComparison.OrdinalIgnoreCase) ? "Argon"
            : id.StartsWith("gemini-", StringComparison.OrdinalIgnoreCase) ? "Gemini"
            : id.StartsWith("3p-", StringComparison.OrdinalIgnoreCase) ? "Claude"
            : groupName.Replace('·', ' ').Trim();
        return (group.Length > 0 ? $"{group} · {period.Replace('·', ' ').Trim()}" : period, minutes);
    }
}
