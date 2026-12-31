// BrimDeck Lite | adapted from BrimDeck v1.4.4 for personal use.
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.Json.Serialization;
using System.Text.RegularExpressions;

namespace BrimDeck.Core;

public enum CompactStyle { Notch, Capsule, Line }
// The screen edge the notch hangs from (DeckSettings.NotchEdge); see EdgeFrame.
public enum ScreenEdge { Top, Bottom, Left, Right }
// 开机自启动: Off; On, the Windows startup entry (Explorer runs those one at a time after sign-in); HighPriority, the startup service,
// which starts BrimDeck as soon as the account signs in (BrimDeck.Startup).
public enum StartupMode { Off, On, HighPriority }
// What the notch or the line hangs from on its edge where a taskbar is: the screen's edge, over the taskbar, or the taskbar's inner
// edge. Without a taskbar on that edge the two are the same line. See DeckSettings.Dock.
public enum EdgeAnchor { Screen, Taskbar }
// PassThrough keeps the style, as Normal does, with mouse pass-through on (MainWindow.ClickThrough). It comes last so that the
// numbers saved for the others stay as they were.
public enum WindowBehavior { Normal, Line, Hide, PassThrough }
// What hovering or clicking the indicator opens (DeckSettings.LineOpens): the panel, or first the capsule or the notch in its place.
public enum IndicatorOpens { Panel, Capsule, Notch }
// BackgroundFullscreen: a full-screen window on the panel's monitor that is not the foreground window.
// Occupied: a window that neither is maximized nor fills the screen overlaps the place of the collapsed panel.
public enum ScreenContext { Desktop, Maximized, Borderless, Exclusive, BackgroundFullscreen, Occupied }
// The monitors that show the panel. Chosen uses DisplayMonitors and falls back to the primary monitor while none of them is connected.
public enum DisplayPlacement { Primary, Chosen }
// A chosen monitor: its device path, and its name at the time, so that a disconnected monitor can still be named. Profile is
// the profile its panel shows, or null for the current one (DeckSettings.CurrentProfile).
public sealed record ChosenDisplay(string Id, string Name)
{
    public Guid? Profile { get; init; }
}
// One app's own answers to the three window rules, as "app rules": for each of the three contexts the app can be in, the
// panel can follow the global rules (null) or choose one of the behaviors they offer. An app with all three set to Normal
// is the full-screen exception as it began: its covering windows leave the panel alone. Path is the executable when it is
// known; an entry with only a name matches any process of that name.
public sealed record FullscreenRule(string Name = "", string Path = "")
{
    public WindowBehavior? Maximized { get; init; }
    public WindowBehavior? Borderless { get; init; }
    public WindowBehavior? Exclusive { get; init; }
}
// An application whose playback the panel leaves out: AppId is the id its media session reports (MediaAppTarget.Ignores),
// Name the name the panel gave it when it was added, and Path its executable when one was found, for the list's icon.
public sealed record IgnoredMediaApp(string AppId = "", string Name = "", string Path = "");
// ZCode reads the ZCode desktop application's local request records and its signed-in Coding Plan quota.
// Dsh reads the DeepSeek account or API key that DeepSeek Harness (desktop app or local web app) signed in with; DeepSeek uses a key entered by hand.
// GrokBot reads the weekly allowance of the Grok Bot desktop app; it is a quota source only.
// Kimi reads the plan quota of the account Kimi Code (CLI, desktop app or VS Code extension) signed in with, and its local session records;
// KimiApi reads the same plan quota with a Kimi Code API key entered by hand. KimiPlatform reads the pay-as-you-go balance of a Kimi
// Open Platform (Moonshot) API key entered by hand, which is billed apart from the membership.
// OpenCode reads the OpenCode Go allowance of the workspace OpenCode (CLI or desktop app) signed in to OpenCode Console with, and its
// local records; OpenCodeGo reads the same allowance with an OpenCode Console API key entered by hand.
// CommandCode reads the plan quota of the account Command Code (CLI or desktop app) signed in with, and its local session records;
// CommandCodeApi reads the same quota with a Command Code API key entered by hand.
// WorkBuddy reads the credits of a WorkBuddy China edition account signed in on its website from settings, and the local session
// records of the WorkBuddy desktop app; WorkBuddyAi does the same for the international edition (WorkBuddy AI).
// MiMo reads the Xiaomi MiMo Desktop membership quota with a Xiaomi account signed in to in BrimDeck, and the local records that
// MiMo Code (CLI) and MiMo Desktop share. MiMoApi reads the Xiaomi MiMo Open Platform account of a pay-as-you-go key entered by
// hand: its balances and the month's charges. MiMoTokenPlan reads the quota of a Token Plan key entered by hand. MiMoLinked reads
// both with the keys Xiaomi MiMo Desktop and MiMo Code linked (MiMoUsage.ReadLinkedKeys); its statistics are MiMo's.
// Qoder reads the credits of the account Qoder (CLI, desktop app or IDE) signed in with, and the token records of Qoder IDE; QoderCn
// does the same for Qoder CN (QoderUsage).
// Qianwen reads the Token Plans (personal and team), the balance and the month's charges of a Qianwen AI platform account signed in
// to from settings; QwenCloud does the same for the international edition, QwenCloud (QianwenUsage).
// QwenWorkCn reads the credits of the account the QwenWork CN (千问办公) desktop app signed in with, and its token records; QwenWork does
// the same for the international edition (QwenWorkUsage).
// Trae reads the USD usage quota and local token records of Trae / TRAE SOLO; TraeCn reads the credits and local token records of Trae CN / TRAE SOLO CN (TraeUsage).
// Doubao reads the personal, team and enterprise quotas of a Doubao / DoubaoWork account signed in from settings; Dola does the same for the international edition (DoubaoQuotaUsage).
// VolcengineArk and BytePlusArk read Coding Plan, Agent Plan (personal, team and enterprise seats) and account balance with an AccessKey ID and Secret Access Key entered by hand, or with an OAuth device sign-in from settings (VolcengineArkUsage).
// Muse reads the weekly allowance of Meta's personal agent with a browser sign-in from settings (MuseUsage); it is not Muse Code.
// Statistics sources are saved as numbers. 8 and 9 were a short-lived split of Claude and are retired:
// SettingsMigrations maps them back to Claude, and later members keep their saved numbers.
public enum ProviderId { Claude, Codex, Antigravity, Cursor, GlmChina, NewApi, Sub2Api, Custom, ZCode = 10, GlmGlobal = 11, Dsh = 12, DeepSeek = 13, GrokBot = 14, Kimi = 15, KimiApi = 16, OpenCode = 17, OpenCodeGo = 18, OpenRouter = 19, Pi = 20, CodeAgent = 21, CommandCode = 22, CommandCodeApi = 23, WorkBuddy = 24, WorkBuddyAi = 25, MiMo = 26, MiMoApi = 27, MiMoTokenPlan = 28, MiMoLinked = 29, KimiPlatform = 30, Qoder = 31, QoderCn = 32, Qianwen = 33, QwenCloud = 34, QwenWorkCn = 35, QwenWork = 36, Trae = 37, TraeCn = 38, Doubao = 39, Dola = 40, VolcengineArk = 41, BytePlusArk = 42, Hermes = 43, CodeBuddy = 44, CodeBuddyCn = 45, Copilot = 46, Muse = 47 }
public enum SettingsTheme { System, Light, Dark }
// Pages are saved as numbers, so new members go at the end; their order in the page switch is DeckSettings.PageOrder.
public enum DeckPage { Usage, Music, Monitor, Clipboard, Devices, Notices, Agenda, Weather, Statistics, Processes }
// Hover: the page of the collapsed part under the pointer (MainWindow.Hover.cs); over a part that names none, the last page.
public enum DefaultDeckPage { Last, Usage, Music, Monitor, Clipboard, Devices, Hover, Notices, Agenda, Weather, Statistics, Processes }
// What the mouse wheel does over the expanded panel. Saved as numbers, so new members go at the end.
public enum MouseWheelAction { None, Pages, Volume }
// What a double click on an end of the collapsed notch or capsule does: turn its auto width on or off, or start moving it
// (MainWindow.Move.cs); the auto width is the default. Moving was the default before 1.4.0; settings files write every member, so
// one saved then keeps moving. Off shows no handle at its ends at all. Saved as numbers, so new members go at the end.
public enum GripDoubleClick { AutoWidth, Move, Off }
public enum CompactMusicText { None, Title, Lyrics }
// What the collapsed music hides while the song is paused: the title or lyric, the cover, or both. Saved as numbers, so new
// members go at the end.
public enum PausedMusicHide { None, Text, Cover, Both }
// How the level bars show the sound. Flow: one value for the whole sound that runs from one end of the bars to the other, so a
// drum beat or a voice is seen crossing them. Spectrum: the sound split by pitch, each bar one band, low on the left and high
// on the right. Saved as numbers, so new members go at the end; a file without it, or with a number not listed, is Flow.
public enum EqualizerMode { Flow = 0, Spectrum = 1 }
// How the collapsed quota rings are drawn (QuotaRing). Nested: up to three rings about one centre, at least 16 DIP across, each quota in
// a ring of its own. Single: one 12 DIP ring per application with its highest share, as before there were nested rings. None: no
// ring at all, only the words chosen beside where the rings would be (DeckSettings.ShowsQuotaRings). Saved as numbers, so new
// members go at the end; a file without it, or with a number not listed, is Single.
public enum QuotaRingStyle { Nested = 0, Single = 1, None = 2 }

public enum CompactPart { Rings, Music, Monitor, Equalizer, Clock, Transfer, Devices, Notices, Agents, Agenda, Weather }
public static class CompactParts
{
    public static IReadOnlyList<CompactPart> Default { get; } = [CompactPart.Rings, CompactPart.Monitor];
    public static List<CompactPart> Normalize(IEnumerable<CompactPart>? order)
        => [.. (order ?? []).Where(Default.Contains).Concat(Default).Distinct()];
}
// Saved settings keep the number, so a new style goes at the end. 1 was the two-line style, the time over the date; the date is
// now a setting of its own (ClockDate), and SettingsMigrations turns that style into the minimal one with the date below.
public enum ClockStyle { Minimal = 0, Digits = 2, Dots, Segment, Neon, Serif, Wide, Condensed, Pixel, Rounded }
public static class ClockStyles
{
    // A style named in a theme file. "stacked", the two-line style of earlier theme files, reads as the minimal style.
    public static bool TryParse(string? name, out ClockStyle style)
    {
        style = ClockStyle.Minimal;
        if (string.Equals(name, "stacked", StringComparison.OrdinalIgnoreCase)) return true;
        return !string.IsNullOrEmpty(name) && char.IsAsciiLetter(name[0]) && Enum.TryParse(name, true, out style) && Enum.IsDefined(style);
    }
}
// The date beside the time (DeckSettings.ClockDate). Above and below put it on a line of its own and set the time smaller.
// Saved as numbers, so new members go at the end.
public enum ClockDatePosition { Right, Left, Above, Below }
public enum ClockDateFormat { MonthDaySlash, MonthDayDash, MonthDayWords, YearSlash, YearDash, YearWords }
public enum ClockWeekday { After, Before, Hidden }
public static class ClockDates
{
    // The date as the clock shows it, in the planner's calendar (AgendaLocale.Main). The dash formats keep two digits for the month and
    // the day, as ISO dates do; the Persian calendar's dates go from the largest part to the smallest, or day first in words.
    public static string Text(DateTime date, ClockDateFormat format, ClockWeekday weekday, bool english)
    {
        var invariant = System.Globalization.CultureInfo.InvariantCulture;
        string day = format switch
        {
            ClockDateFormat.MonthDayDash => date.ToString("MM-dd", invariant),
            ClockDateFormat.MonthDayWords => english ? date.ToString("MMM d", invariant) : $"{date.Month}月{date.Day}日",
            ClockDateFormat.YearSlash => english ? date.ToString("M/d/yyyy", invariant) : date.ToString("yyyy/M/d", invariant),
            ClockDateFormat.YearDash => date.ToString("yyyy-MM-dd", invariant),
            ClockDateFormat.YearWords => english ? date.ToString("MMM d, yyyy", invariant) : $"{date.Year}年{date.Month}月{date.Day}日",
            _ => date.ToString("M/d", invariant)
        };
        string name = english ? date.ToString("ddd", invariant) : "周" + "日一二三四五六"[(int)date.DayOfWeek];
        return weekday switch { ClockWeekday.Before => name + " " + day, ClockWeekday.Hidden => day, _ => day + " " + name };
    }
}
// Every clock style takes this one color. Gradient spreads ClockGradient across the digits, Custom is ClockCustomColor,
// and Cover follows the color picked from the playing song's cover. Saved as numbers, so new members go at the end.
public enum ClockColor { White, Amber, Cyan, Pink, Lime, Gradient, Cover, Custom }

public static class ClockColors
{
    public const string DefaultCustom = "#B9A8FF";
    // The clock colors a panel theme may give its own shade (see PanelPalette.ClockPreset), and their names in theme files.
    public static readonly IReadOnlyList<ClockColor> Swatches = [ClockColor.Amber, ClockColor.Cyan, ClockColor.Pink, ClockColor.Lime];
    public static string Key(ClockColor color) => color.ToString().ToLowerInvariant();
    // The built-in colors of the amber, cyan, pink and lime swatches; a panel theme can replace them (PanelPalette.ClockPreset).
    public static string Preset(ClockColor color) => color switch
    { ClockColor.Amber => "#FF9F43", ClockColor.Cyan => "#5CE1E6", ClockColor.Pink => "#FF8FB1", ClockColor.Lime => "#E4FF6A", _ => "#F5F5F7" };
    // Every gradient has three colors: start, middle and end.
    public static readonly string[] Sunset = ["#FFB38A", "#FF7EB3", "#B69CFF"];
    public static IReadOnlyList<(string Name, string[] Stops)> Gradients =>
    [
        (Loc.T("日落", "Sunset"), Sunset),
        (Loc.T("海洋", "Ocean"), ["#7CF3FF", "#4FA8FF", "#6A6CFF"]),
        (Loc.T("极光", "Aurora"), ["#8BFFB0", "#5CE1E6", "#B69CFF"]),
        (Loc.T("火焰", "Ember"), ["#FFE27A", "#FF9F43", "#FF5E5E"]),
        (Loc.T("霓虹", "Neon"), ["#FF5CF0", "#A66BFF", "#5CE1E6"])
    ];
    // Under Windows' high contrast the clock is the system's window text (the high contrast palette's clock color, which "white"
    // stands for) whatever color, gradient or cover was chosen, at full strength and with no glow. The choice itself is kept,
    // so the clock is drawn as chosen again when high contrast is turned off.
    public static ClockColor Shown(ClockColor chosen, bool highContrast) => highContrast ? ClockColor.White : chosen;
    public static bool Glows(ClockStyle style, bool highContrast) => !highContrast && style is ClockStyle.Neon or ClockStyle.Segment;
}

// A dashboard column has an identity independent of either data source.
public sealed class AppEntry
{
    private ProviderId? _usageSource;
    public Guid InstanceId { get; set; } = Guid.NewGuid();
    [JsonConverter(typeof(QuotaSourceConverter))]
    public ProviderId QuotaSource { get; set; }
    public ProviderId UsageSource { get => _usageSource ?? (ProviderCatalog.IsUsageSource(QuotaSource) ? QuotaSource : QuotaSource == ProviderId.MiMoLinked ? ProviderId.MiMo : ProviderId.Claude); set => _usageSource = value; }
    public string Site { get; set; } = "";
    public string Script { get; set; } = "";
    public Guid SecretRevision { get; set; }
    // A new login gets a new storage key and cache lifetime, separate from any API key on the row.
    // Empty keeps the old shared session until this particular row signs in or out.
    // Sharing the original grant avoids renewing the same refresh token twice.
    public Guid LoginRevision { get; set; }
    public string CopilotAccountId { get; set; } = "";
    [JsonIgnore] public Guid LoginKey => LoginRevision == Guid.Empty ? Guid.Empty : new Guid(
        System.Security.Cryptography.SHA256.HashData(System.Text.Encoding.UTF8.GetBytes($"quota/{QuotaSource}/{InstanceId:N}/{LoginRevision:N}")).AsSpan(0, 16));
    // Claude and Grok Bot rows only: read the quota from the account API. When off, the row sends no request and shows the
    // quota the desktop app (Claude or Grok Bot) recorded on this PC. Each row has its own choice.
    public bool QuotaOnline { get; set; } = true;
    // Independent consent for this source. Historical totals are always read locally.
    public bool LiveQuota { get; set; }
    // New API, Sub2API and custom rows: also send requests, and so the API key, over plain HTTP to any address, such as a
    // gateway on a NAS or reached through Tailscale. Off by default; HTTP to this PC is allowed either way.
    public bool AllowHttp { get; set; }
    // Rows whose source reports an account balance without a total (ProviderCatalog.HasAccountBalance): the balance that counts
    // as 0% used, in the balance's own currency. The account balance is then drawn as (target − balance) / target used, with
    // the warning and critical levels of any quota, and 0% while the balance is above the target. New rows start at 100;
    // null, saved when the field is cleared, shows the bare amount.
    public decimal? BalanceTarget { get; set; } = 100;
    [JsonIgnore] public string ConfigurationKey => ProviderCatalog.ConfigurationKey(this);
    // Shorthand for QuotaSource in code. The "Id" member of old files is converted by SettingsMigrations.
    [JsonIgnore] public ProviderId Id { get => QuotaSource; set => QuotaSource = value; }
    // Empty means the automatically supplied quota-source name.
    public string DisplayName { get; set; } = "";
    [JsonIgnore] public string Name => string.IsNullOrWhiteSpace(DisplayName) ? AppPresets.Name(QuotaSource) : DisplayName;
    public bool Enabled { get; set; } = true;
    public string ThemeColor { get; set; } = "";
    public string WarningColor { get; set; } = "";
    public string CriticalColor { get; set; } = "";
    // The chosen color or the application's preset, before any panel theme; the panel draws PanelTheme.AppTheme and friends.
    [JsonIgnore] public string Theme => ThemeColor.Length > 0 ? ThemeColor : AppPresets.ThemeColor(QuotaSource);
    [JsonIgnore] public string Warning => WarningColor.Length > 0 ? WarningColor : AppPresets.WarningColor;
    [JsonIgnore] public string Critical => CriticalColor.Length > 0 ? CriticalColor : AppPresets.CriticalColor;
    // Daily off-peak periods in local time. Inside one, the panel draws this row's quotas in the off-peak colors: below the
    // warning level in OffPeakColor, and at the warning and critical levels in OffPeakWarningColor and OffPeakCriticalColor.
    // Each one left unchosen keeps the row's usual color for that level. Empty periods mean no off-peak time.
    public List<OffPeakPeriod> OffPeak { get; set; } = [];
    public string OffPeakColor { get; set; } = "";
    public string OffPeakWarningColor { get; set; } = "";
    public string OffPeakCriticalColor { get; set; } = "";
    // This row's collapsed quota ring (QuotaRing.For). SingleRingQuota: the quota (UsageMetric.Id) the single ring shows; empty
    // shows the default. RingQuotas: the quotas the nested rings show by place, outer, middle and inner, an empty string for a ring
    // left out (QuotaRing.Slots); an empty list shows the default rings. The letter inside always comes from the display name
    // (CompactMusicLayout.RingLetterFor).
    // QuotaTargets: the amount that counts as 100% for each other balance or amount spent (UsageMetric.Id → amount), such as a gift
    // balance, a key's balance or today's spending, as BalanceTarget is for the account balance; the rings, the panel's bars and the
    // notices all follow it (DashboardUsage.Quota).
    public string SingleRingQuota { get; set; } = "";
    public List<string> RingQuotas { get; set; } = [];
    // The quotas written beside the collapsed ring (UsageMetric.Id); empty writes the ones the ring shows (QuotaRing.DetailMetrics).
    public List<string> CompactQuotas { get; set; } = [];
    // Display priority for quota groups in the expanded panel (group names in preferred order).
    public List<string> QuotaGroupOrder { get; set; } = [];
    public Dictionary<string, decimal> QuotaTargets { get; set; } = [];
    public bool IsOffPeak(DateTime local) => OffPeak?.Any(period => period.Contains(local)) == true;
    // The next minute at which this row enters or leaves its off-peak time; null without periods, or when the state never
    // changes in the week ahead. The state changes only at a period's start or end, or at midnight where the day changes, so
    // the first of those that flips it is taken.
    public DateTime? NextOffPeakChange(DateTime local)
    {
        if (OffPeak is not { Count: > 0 }) return null;
        bool now = IsOffPeak(local);
        var minute = local.Date.AddMinutes(local.Hour * 60 + local.Minute);
        int[] boundaries = [.. OffPeak.SelectMany(period => new[] { period.Start, period.End }).Append(0).Distinct()];
        return Enumerable.Range(0, 8).SelectMany(day => boundaries.Select(boundary => local.Date.AddDays(day).AddMinutes(boundary)))
            .Where(at => at > minute).Order().Cast<DateTime?>().FirstOrDefault(at => IsOffPeak(at!.Value) != now);
    }
    public AppEntry Copy()
    {
        var copy = (AppEntry)MemberwiseClone();
        copy.UsageSource = UsageSource;
        copy.OffPeak = [.. (OffPeak ?? []).Select(period => period.Copy())];
        copy.RingQuotas = [.. RingQuotas ?? []];
        copy.CompactQuotas = [.. CompactQuotas ?? []];
        copy.QuotaGroupOrder = [.. QuotaGroupOrder ?? []];
        copy.QuotaTargets = new(QuotaTargets ?? []);
        return copy;
    }
    public void Normalize()
    {
        UsageSource = ProviderCatalog.IsUsageSource(UsageSource) ? UsageSource : ProviderId.Claude;
        Site = ProviderCatalog.NormalizeSite(Site ?? "", QuotaSource != ProviderId.Custom);
        Script ??= "";
        // A custom row always starts from the template, which is the only place its return format is described.
        DisplayName = Regex.Replace(DisplayName ?? "", @"\s+", " ").Trim();
        if (DisplayName.Length > 64) DisplayName = DisplayName[..64];
        ThemeColor = AppPresets.NormalizeColor(ThemeColor);
        WarningColor = AppPresets.NormalizeColor(WarningColor);
        CriticalColor = AppPresets.NormalizeColor(CriticalColor);
        BalanceTarget = BalanceTarget is { } target && decimal.Round(target, 2, MidpointRounding.AwayFromZero) is > 0 and <= AppPresets.MaximumBalanceTarget and var rounded ? rounded : null;
        OffPeak = [.. (OffPeak ?? []).Where(period => period is not null).Select(period => period.Normalized()).Where(period => period.Days != 0).Take(AppPresets.MaximumOffPeakPeriods)];
        OffPeakColor = AppPresets.NormalizeColor(OffPeakColor);
        OffPeakWarningColor = AppPresets.NormalizeColor(OffPeakWarningColor);
        OffPeakCriticalColor = AppPresets.NormalizeColor(OffPeakCriticalColor);
        SingleRingQuota = (SingleRingQuota ?? "").Trim();
        if (SingleRingQuota.Length > 500) SingleRingQuota = "";
        RingQuotas = QuotaRing.Slots(RingQuotas);
        CompactQuotas = (CompactQuotas ?? []).Select(id => id?.Trim() ?? "").Where(id => id.Length is > 0 and <= 500).Distinct(StringComparer.Ordinal).Take(100).ToList();
        QuotaGroupOrder = (QuotaGroupOrder ?? []).Select(group => group?.Trim() ?? "").Where(group => group.Length is > 0 and <= 100).Distinct(StringComparer.Ordinal).Take(32).ToList();
        QuotaTargets = (QuotaTargets ?? []).Where(pair => pair.Key.Length is > 0 and <= 500 && pair.Value > 0 && pair.Value <= AppPresets.MaximumBalanceTarget).Take(32)
            .ToDictionary(pair => pair.Key, pair => decimal.Round(pair.Value, 2, MidpointRounding.AwayFromZero));
    }
}

// One off-peak period on the days it names: Start and End are minutes after local midnight. An End before Start runs past
// midnight into the next day; an End equal to Start covers the whole day. Days holds a bit for each day the period starts
// on, Monday first (OffPeakWeek.DayOf); a file written before days existed has none and so means every day.
public sealed class OffPeakPeriod
{
    public const int Day = 24 * 60, EveryDay = 0b111_1111;
    public int Start { get; set; }
    public int End { get; set; } = 8 * 60;
    public int Days { get; set; } = EveryDay;
    public OffPeakPeriod Copy() => (OffPeakPeriod)MemberwiseClone();
    public OffPeakPeriod Normalized() => new() { Start = Math.Clamp(Start, 0, Day - 1), End = Math.Clamp(End, 0, Day - 1), Days = Days & EveryDay };
    public bool On(int day) => (Days >> day & 1) != 0;
    public bool Contains(DateTime local)
    {
        int minute = local.Hour * 60 + local.Minute, day = OffPeakWeek.DayOf(local), before = (day + 6) % 7;
        if (Start == End) return On(day);
        return Start < End ? On(day) && minute >= Start && minute < End : On(day) && minute >= Start || On(before) && minute < End;
    }
    public static string Format(int minutes) => $"{minutes / 60:00}:{minutes % 60:00}";
}

public static class AppPresets
{
    // Any number of applications can be configured; at most this many are shown at once, the first ones switched on.
    public const int MaximumShownApps = 7;
    // A long list would be hard to review, and the exceptions are meant for a few shell-level apps.
    public const int MaximumFullscreenExceptions = 32;
    public const int MaximumIgnoredMediaApps = 32;
    public const int MaximumLyricPlayers = 32;
    public const string WarningColor = "#E5C890", CriticalColor = "#E78284";
    // Painted half hours give at most 24 periods a day, and days with the same periods share them.
    public const int MaximumOffPeakPeriods = 7 * 24;
    public const decimal MaximumBalanceTarget = 1_000_000_000;
    public const double WarningPercent = 70, CriticalPercent = 90;
    // Each column needs this much width; the panel's minimum width follows the number of enabled applications.
    public const double MinimumColumnWidth = 150;
    public static readonly string[] Palette =
    [
        "#E5A385", "#F0B37E", "#E5C890", "#98DBB0", "#7FD1C4", "#9CB9FF",
        "#B9A8FF", "#E7A0D0", "#E78284", "#D4D5DF", "#8E8E93", "#F5F5F7"
    ];
    public static string Name(ProviderId id) => ProviderCatalog.Name(id);
    // The original preset colors: coral for Claude, mint for Codex, periwinkle for Antigravity, light gray for Cursor.
    public static string ThemeColor(ProviderId id) => id switch
    { ProviderId.Claude => "#E5A385", ProviderId.Codex => "#98DBB0", ProviderId.Antigravity => "#9CB9FF", ProviderId.ZCode => "#3A538D", ProviderId.Copilot => "#A68CFF", ProviderId.Dsh => "#6081DA", ProviderId.Kimi => "#68CDEB", ProviderId.OpenCode => "#8E8E93", ProviderId.CodeAgent => "#22D3C5", ProviderId.CommandCode => "#7A60E3", ProviderId.CodeBuddy or ProviderId.CodeBuddyCn => "#684AF5", ProviderId.WorkBuddy or ProviderId.WorkBuddyAi => "#98DBB0", ProviderId.MiMo or ProviderId.MiMoLinked => "#FF6900", ProviderId.Qoder or ProviderId.QoderCn => "#27BD51", ProviderId.QwenWorkCn or ProviderId.QwenWork => "#1DCA63", ProviderId.Trae or ProviderId.TraeCn => "#32F08C", ProviderId.Doubao or ProviderId.Dola => "#5BA4FF", ProviderId.VolcengineArk or ProviderId.BytePlusArk => "#4F8CFF", ProviderId.Muse => "#3D8BFF",
      ProviderId.GlmChina or ProviderId.GlmGlobal or ProviderId.MiMoApi or ProviderId.MiMoTokenPlan or ProviderId.Qianwen or ProviderId.QwenCloud or ProviderId.DeepSeek or ProviderId.KimiApi or ProviderId.KimiPlatform or ProviderId.OpenCodeGo or ProviderId.CommandCodeApi or ProviderId.OpenRouter or ProviderId.NewApi or ProviderId.Sub2Api or ProviderId.Custom => ManualColor, _ => "#D4D5DF" };
    // Sources entered by hand share one purple by default.
    public const string ManualColor = "#CC9EED";
    public static int Level(double usedPercent) => usedPercent >= CriticalPercent ? 2 : usedPercent >= WarningPercent ? 1 : 0;
    public static bool IsColor(string value) => Regex.IsMatch(value, "^#[0-9A-Fa-f]{6}$");
    public static string NormalizeColor(string? value)
    {
        var text = (value ?? "").Trim();
        if (text.Length == 6 && Regex.IsMatch(text, "^[0-9A-Fa-f]{6}$")) text = "#" + text;
        return IsColor(text) ? "#" + text[1..].ToUpperInvariant() : "";
    }
}

public enum PanelSize { Compact, Standard, Spacious }

// Use the same presets across the deck, leaving the original manual edge grips available.
public static class PanelSizes
{
    public static (double Width, double Height) For(PanelSize size) => size switch
    {
        PanelSize.Compact => (490, 190),
        PanelSize.Spacious => (600, 236),
        _ => (DeckPages.DefaultWidth, DeckPages.DefaultHeight)
    };
}

public sealed class DeckSettings
{
    private List<AppEntry>? _apps;
    private List<CompactReading>? _readings;
    private List<ExpandedReading>? _expanded;
    private List<CompactPart> _notchOrder = [.. CompactParts.Default], _capsuleOrder = [.. CompactParts.Default];
    private List<DeckPage> _pageOrder = [.. DeckPages.Order];
    // Version of the BrimDeck that last saved settings.json; see SettingsMigrations. Empty in files saved before 0.1.0.
    public string AppVersion { get; set; } = "";
    // 开机自启动. The Windows startup entry and the startup service are what count (StartupRegistration); this follows them.
    private StartupMode _startupMode;
    public StartupMode StartupMode { get => _startupMode; set => _startupMode = Enum.IsDefined(value) ? value : StartupMode.Off; }
    // The on/off switch StartupMode replaced (SettingsMigrations.StartupModeFromSwitch). Written to match the mode, for older versions.
    public bool LaunchAtStartup => StartupMode != StartupMode.Off;
    // 提高运行优先级: tells Windows not to slow BrimDeck down (ProcessSpeed). Off, Windows decides from the window's state.
    public bool FullSpeed { get; set; }
    // Off, the notification area has no BrimDeck icon. Starting BrimDeck again then shows the panels and the settings
    // (App.ShowFromRelaunch), and the settings window has its own exit button.
    public bool ShowTrayIcon { get; set; } = true;
    public SettingsTheme Theme { get; set; } = SettingsTheme.System;
    // The panel's color theme (see PanelThemes): "system", "dark", "light", a built-in theme or a theme file's id.
    // The dark default is the original look. An id whose file is missing is kept and shown as the dark theme meanwhile.
    public string PanelTheme { get; set; } = PanelThemes.Dark;
    // What the user changed under each panel theme, by theme id (see ThemeChoices); the theme in use keeps its choices in the
    // ordinary settings, and they are saved here when another theme is chosen.
    public Dictionary<string, ThemeChoices> ThemeChoices { get; set; } = [];
    // When a theme with a night look shows its day look: "HH:mm-HH:mm" local time, "system" to follow Windows' dark and light
    // mode, or empty for the theme's own choice (PanelThemes.DaylightModeOf).
    public string ThemeDaylight { get; set; } = "";
    // A first start replaces the default with the Windows display language (SettingsStore.Load); files saved before
    // English existed are Chinese (SettingsMigrations).
    public string Language { get; set; } = Loc.English;
    // The time zone times are shown in (DeckTime): a zone id of Windows, or empty to follow Windows.
    public string TimeZone { get; set; } = "";
    // The family the interface's text is drawn in (UiFonts), in front of the app's own fonts; empty is those fonts alone, as before
    // the setting existed. Icons, figures in code and the clock styles' own faces are not affected. A file without it reads as empty.
    public string UiFont { get; set; } = "";
    // On, the settings window is drawn in the chosen font too; off (the default), it keeps the app's own fonts. Either way the
    // font row itself keeps them, so a font that is hard to read can still be changed back.
    public bool SettingsFollowsFont { get; set; }
    public CompactStyle Style { get; set; } = CompactStyle.Line;
    // The notch or the capsule last chosen, which the line style hotkey (HotkeyKind.LineStyle) returns to from the line. Normalize
    // keeps it up to date.
    public CompactStyle ShapeStyle { get; set; } = CompactStyle.Notch;
    // Size and position of each collapsed style in DIPs; limits and defaults are in CollapsedLimits. OffsetX moves the surface
    // from the centre; each monitor narrows the offset to what fits (CollapsedGeometry) without changing the saved value.
    public double NotchWidth { get; set; } = CollapsedLimits.NotchWidthDefault;
    public double NotchHeight { get; set; } = CollapsedLimits.NotchHeightDefault;
    public double NotchOffsetX { get; set; } = CollapsedLimits.OffsetDefault;
    // The edge the notch hangs from. On the other edges it keeps its width (along the edge), height and offset (along the edge
    // too); see EdgeFrame. The capsule always sits below the top edge.
    public ScreenEdge NotchEdge { get; set; } = ScreenEdge.Top;
    // What the notch hangs from on that edge; null until chosen, which is the screen's edge at the top and the taskbar's elsewhere,
    // as before the choice existed.
    public EdgeAnchor? NotchAnchor { get; set; }
    // The edge and the anchor of the line, as the notch's; the line keeps to the taskbar's side by default. A window rule that turns
    // the notch or the capsule into the line shows it where the line's own settings put it.
    public ScreenEdge LineEdge { get; set; } = ScreenEdge.Top;
    public EdgeAnchor? LineAnchor { get; set; }
    // Where a style works from: the edge and whether it hangs from the screen's edge over a taskbar there (EdgeFrame.For). The
    // capsule floats below the top of the screen.
    public (ScreenEdge Edge, bool OverTaskbar) Dock(CompactStyle style) => style switch
    {
        CompactStyle.Notch => (NotchEdge, Anchor(style, NotchEdge, NotchAnchor) == EdgeAnchor.Screen),
        CompactStyle.Line => (LineEdge, Anchor(style, LineEdge, LineAnchor) == EdgeAnchor.Screen),
        _ => (ScreenEdge.Top, true)
    };
    public static EdgeAnchor Anchor(CompactStyle style, ScreenEdge edge, EdgeAnchor? chosen)
        => chosen ?? (style == CompactStyle.Notch && edge == ScreenEdge.Top ? EdgeAnchor.Screen : EdgeAnchor.Taskbar);
    public ScreenEdge CompactEdge(CompactStyle style) => style == CompactStyle.Line ? LineEdge : style == CompactStyle.Notch ? NotchEdge : ScreenEdge.Top;
    public double CapsuleWidth { get; set; } = CollapsedLimits.CapsuleWidthDefault;
    public double CapsuleHeight { get; set; } = CollapsedLimits.CapsuleHeightDefault;
    public double CapsuleOffsetX { get; set; } = CollapsedLimits.OffsetDefault;
    // Distance from the top of the work area, negative over a top taskbar. Saved from -4000 to 4000; each monitor keeps the capsule
    // between its own top and bottom (CollapsedGeometry.CapsuleTopRange).
    public double CapsuleTop { get; set; } = CollapsedLimits.CapsuleTopDefault;
    public double LineLength { get; set; } = CollapsedLimits.LineLengthDefault;
    // In half-DIP steps.
    public double LineThickness { get; set; } = CollapsedLimits.LineThicknessDefault;
    public double LineTop { get; set; } = CollapsedLimits.LineTopDefault;
    public double LineOffsetX { get; set; } = CollapsedLimits.OffsetDefault;
    // What hovering or clicking the indicator opens (ClickToExpand decides which): the panel, or first the capsule or the notch in the
    // indicator's place, read-only, whose click opens the panel (IndicatorPeek). Either shows what its own style is set to show, at its
    // size. It applies to every indicator, the chosen style and the one a window rule shows.
    public IndicatorOpens LineOpens { get; set; }
    // The global shortcuts (HotkeyKind), all unset by default; Hotkey and SetHotkey reach them by kind.
    // Mouse pass-through: hovering does not open the panel and every click goes to the window beneath; only the shortcuts open
    // it. ClickThroughPanel lets the open panel take clicks as usual; ClickThroughKeyboard lets a panel opened by a shortcut take
    // the keyboard and Esc, which it otherwise leaves to the window in use (a game).
    public bool ClickThrough { get; set; }
    // A profile rule turned ClickThrough on (ProfileRule.ClickThrough): it goes off again when no rule that asks for it holds,
    // or when BrimDeck starts again. The user turning pass-through on or off clears it, so their choice stays.
    public bool ClickThroughByRule { get; set; }
    public bool ClickThroughPanel { get; set; }
    public bool ClickThroughKeyboard { get; set; }
    public bool NotchSummary { get; set; } = true;
    public bool CapsuleSummary { get; set; } = true;
    // Writes each application's first letter (or digit) of its name inside its collapsed quota ring, in the notch, the capsule and
    // the side column. Off by default; a file without it reads as off.
    public bool QuotaRingLetters { get; set; }
    // Shows each application's name, quota label, quota figure (a share, or an amount for a balance or a spend) or reset countdown
    // beside its collapsed quota ring. Off by default.
    public bool QuotaRingNames { get; set; }
    public bool QuotaRingLabels { get; set; }
    public bool QuotaRingFigures { get; set; }
    public bool QuotaRingResets { get; set; }
    // Without rings the words are all that shows: they are always written, and with none chosen (a file edited by hand) the name
    // and the figure are (WritesQuotaName, WritesQuotaFigure).
    [JsonIgnore] public bool ShowsQuotaRings => QuotaRingStyle != QuotaRingStyle.None;
    [JsonIgnore] private bool ChoosesQuotaDetails => QuotaRingNames || QuotaRingLabels || QuotaRingFigures || QuotaRingResets;
    [JsonIgnore] public bool ShowsQuotaDetails => !ShowsQuotaRings || ChoosesQuotaDetails;
    [JsonIgnore] public bool WritesQuotaName => QuotaRingNames || !ShowsQuotaRings && !ChoosesQuotaDetails;
    [JsonIgnore] public bool WritesQuotaFigure => QuotaRingFigures || !ShowsQuotaRings && !ChoosesQuotaDetails;
    // The quota rings' style (QuotaRingStyle), in every style and in the side column; each application's choice of quotas for it is
    // its own (AppEntry.SingleRingQuota, AppEntry.RingQuotas).
    public QuotaRingStyle QuotaRingStyle { get => _quotaRingStyle; set => _quotaRingStyle = Enum.IsDefined(value) ? value : QuotaRingStyle.Single; }
    private QuotaRingStyle _quotaRingStyle = QuotaRingStyle.Single;
    // The rings' arcs show what is left of each quota instead of what is used. Off by default; a file without it reads as off.
    public bool QuotaRingRemaining { get; set; }
    public bool NotchClock { get; set; }
    public bool CapsuleClock { get; set; } = true;
    public ClockStyle ClockStyle { get; set; }
    public ClockColor ClockColor { get; set; }
    public string ClockCustomColor { get; set; } = ClockColors.DefaultCustom;
    public List<string> ClockGradient { get; set; } = [.. ClockColors.Sunset];
    public bool Clock24Hour { get; set; } = true;
    public bool ClockSeconds { get; set; }
    // The date beside the clock, in the clock's style (ClockDates).
    public bool ClockDate { get; set; }
    public ClockDatePosition ClockDatePosition { get; set; }
    public ClockDateFormat ClockDateFormat { get; set; }
    public ClockWeekday ClockWeekday { get; set; }
    public DefaultDeckPage DefaultPage { get; set; }
    // A right click on the expanded panel opens the settings window.
    public bool RightClickSettings { get; set; } = true;
    // The expanded panel's handles (ResizeGripLayer): its edges resize it and the handle above its clock moves it. Turned off,
    // none of them shows or works; the resize shortcut still does.
    public bool PanelHandles { get; set; } = true;
    // A notch or capsule wider than every page opens its panel under the pointer when hovered, instead of at its middle.
    public bool ExpandAtPointer { get; set; }
    // What the mouse wheel does while the panel is expanded; scrolling parts of a page keep their wheel.
    public MouseWheelAction MouseWheel { get; set; } = MouseWheelAction.Pages;
    // Read only to carry the switch of a file saved before MouseWheel existed; Normalize moves it across and the member
    // then disappears from the saved file.
    [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    public bool? MouseWheelPages { get; set; }
    public DeckPage LastPage { get; set; }
    public double Width { get; set; } = DeckPages.DefaultWidth;
    public double Height { get; set; } = DeckPages.DefaultHeight;
    // The matching preset, or null for a custom size. Ignore legacy preset names during deserialization.
    public PanelSize? QuickSize => CurrentPreset;
    // BrimDeck drawn larger, in percent (PanelScales): the collapsed surface and the expanded panel, its pages, header and menus
    // grow together, as Windows' display scaling would for BrimDeck alone. Sizes stay saved before the scale.
    public int PanelScale { get; set; } = PanelScales.Default;
    // How see-through the panel is, in percent (0 is opaque), the collapsed panel (notch, capsule, indicator) and the expanded one
    // each on its own: the surface (the base color and the theme's layers), the rim (the outline) and the content (the text, icons
    // and pictures on the panel). A file saved before they were apart had one SurfaceTransparency for both surfaces
    // (SettingsMigrations.SurfaceTransparencyApart); its rims and content were drawn opaque.
    public int CompactSurfaceTransparency { get; set; }
    public int ExpandedSurfaceTransparency { get; set; }
    public int CompactRimTransparency { get; set; }
    public int ExpandedRimTransparency { get; set; }
    public int CompactContentTransparency { get; set; }
    public int ExpandedContentTransparency { get; set; }
    public const int MaxSurfaceTransparency = 100;
    // Fainter content cannot be read.
    public const int MaxContentTransparency = 70;
    // Menus, tooltips and pop-ups take the expanded surface's transparency up to this much, so they stay seen and can be clicked.
    public const int MaxGlassTransparency = 90;
    public int SurfaceTransparencyOf(bool expanded) => expanded ? ExpandedSurfaceTransparency : CompactSurfaceTransparency;
    public int RimTransparencyOf(bool expanded) => expanded ? ExpandedRimTransparency : CompactRimTransparency;
    public int ContentTransparencyOf(bool expanded) => expanded ? ExpandedContentTransparency : CompactContentTransparency;
    // Whether text is drawn over or through anything see-through in either form, which changes how it is smoothed (PanelTheme.Use).
    [JsonIgnore] public bool SeeThrough => CompactSurfaceTransparency > 0 || ExpandedSurfaceTransparency > 0
        || CompactContentTransparency > 0 || ExpandedContentTransparency > 0;
    public int OpenDelay { get; set; } = 0;
    // The collapsed panel opens on a click instead of on hover; OpenDelay then does not apply.
    public bool ClickToExpand { get; set; }
    public int CloseDelay { get; set; } = 0;
    public int AnimationDuration { get; set; } = 360;
    public bool Animations { get; set; } = true;
    // The panel stays above other windows. Off, it is an ordinary window that others cover: it comes to the front when it
    // opens, and over the desktop while the desktop is shown; ForceTopmost then does not apply. The window rules still do:
    // Normal leaves it covered, Line puts the indicator above the window that fills the screen, Hide hides it.
    public bool AlwaysOnTop { get; set; } = true;
    // The panel stays above other always-on-top windows too: the part one covers is shown above it in a window of a higher band
    // (TaskbarMirror), so the panel stays on top without raising itself again and again. Where that window cannot be made, the
    // panel is raised again whenever it is covered.
    public bool ForceTopmost { get; set; }
    // The panel window can be captured on its own by recording apps (OBS window capture). Off, the window keeps the no-activate
    // style that recording apps cannot capture, and that keeps it out of Alt+Tab.
    public bool WindowCapture { get; set; }
    // The collapsed panel moves by a pixel every few minutes, so that an OLED screen does not wear unevenly under it (PixelShift).
    public bool PixelShift { get; set; }
    public WindowBehavior Maximized { get; set; } = WindowBehavior.Line;
    public WindowBehavior Borderless { get; set; } = WindowBehavior.Hide;
    public WindowBehavior Exclusive { get; set; } = WindowBehavior.Hide;
    // A window that overlaps the place of the collapsed panel in its own style, such as one dragged under it. Maximized and
    // full-screen windows follow the rules above; the app rules do not choose for this one.
    public WindowBehavior Occupied { get; set; } = WindowBehavior.Line;
    // Whether a window behind the foreground one counts too: maximized or borderless across the panel's monitor, it calls for
    // the same rule as if it were in front. Off, only the foreground window is read, as before the background was looked at.
    public bool BackgroundWindows { get; set; } = true;
    // Applications whose windows are not counted as full screen, so that a desktop beautification tool does not hide the
    // panel. Empty by default: every app follows the rules above.
    public List<FullscreenRule> FullscreenRules { get; set; } = [];
    // Read only to carry the exceptions of a file saved before app rules existed; Normalize moves them across and the
    // member then disappears from the saved file.
    public sealed record LegacyFullscreenException(string Name = "", string Path = "");
    public List<LegacyFullscreenException> FullscreenExceptions { get; set; } = [];
    public DisplayPlacement Display { get; set; }
    // Kept while Display is Primary, so that choosing displays again restores them.
    public List<ChosenDisplay> DisplayMonitors { get; set; } = [];
    public bool UsagePage { get; set; } = true;
    // Previous versions stored one Copilot selector here. Normalize transfers it to every existing Copilot row.
    public string CopilotAccountId { get; set; } = "";
    // The system monitor page; it reads the system only while it is open on screen.
    public bool MonitorPage { get; set; } = true;
    public bool LowQuotaAlerts { get; set; } = true;
    public bool QuotaResetAlerts { get; set; } = true;
    public bool ToggleShortcut { get; set; } = true;
    // Lite.4 used independent page sizes. Export compatible keys for downgrade but never load a second size.
    public double StatisticsWidth => Width;
    public double StatisticsHeight => Height;
    public double ProcessesWidth => Width;
    public double ProcessesHeight => Height;
    public double MonitorWidth => Width;
    public double MonitorHeight => Height;
    public MonitorPalette MonitorPalette { get; set; } = MonitorPalette.Theme;
    // The Custom scheme's colors; kept while another scheme is chosen.
    public MonitorCustomColors MonitorCustomColors { get; set; } = new();
    // The collapsed readings' colors at the warning and critical levels (ReadingLevels), "#RRGGBB", or null for the panel
    // theme's warning and critical colors. The expanded page does not change color by level.
    public string? CompactWarningColor { get; set; }
    public string? CompactCriticalColor { get; set; }
    // How the processor's cores are drawn, collapsed and expanded: columns, a dot matrix, or by the count and the room (Auto).
    public CoreDisplay CoreDisplay { get; set; } = CoreDisplay.Auto;
    public int CoreMatrixColumns { get; set; }
    // Null means this profile has never edited the grid and should seed it from the older reading/card settings; an empty list is
    // an explicit choice to show no grid tiles. Saved under its own name: the grid had two columns before it was ever released, and
    // tiles saved then are not read as four-column ones.
    [JsonPropertyName("ExpandedLayoutGrid")]
    public List<ExpandedGridTile>? ExpandedGridTiles { get; set; }
    public bool ExpandedCustomCards { get; set; }
    public List<ExpandedCard> ExpandedCardOrder { get; set; } = [];
    // The span the traffic shown beside the network's rates is summed over, from Windows' own record (TrafficPeriods).
    public TrafficPeriod MonitorTrafficPeriod { get; set; } = TrafficPeriod.Today;
    // Memory and the drives show what is free in place of what is in use, collapsed and expanded alike: the figures, the dials and
    // the bars. Their color still follows the share in use (ReadingLevels), so little room left shows as a warning.
    public bool MonitorShowFree { get; set; }
    public bool MonitorProcesses { get; set; } = true;
    // Zero lets the original process grid fill the available space.
    public int ProcessLimit { get; set; } = 8;
    public void ChooseProcessLimit(int limit)
    {
        ProcessLimit = limit is 5 or 8 or 12 ? limit : 0;
    }
    public void ShowReadings(bool visible, params ExpandedItem[] items)
    {
        var readings = ExpandedReadings;
        foreach (var entry in readings.Where(r => items.Contains(r.Item))) entry.Visible = visible;
        ExpandedTable = readings;
    }
    public ProcessSort MonitorSort { get; set; }
    public MonitorMain MonitorMain { get; set; }
    // The graphics adapter the monitor shows, by its key (GpuSample.Key), and its name to find it by should its ids change and to
    // name it while it is not connected; null for 自动 (GpuChoice.Auto). Files saved before there was a choice read as 自动.
    public string? MonitorGpu { get; set; }
    public string? MonitorGpuName { get; set; }
    // Where the graphics adapters' usage comes from, on the page and the collapsed row alike (GpuUsageSource).
    public GpuUsageSource MonitorGpuUsage { get; set; }
    // The expanded page shows the temperatures the system reports (Temperatures); off, none are read for it. Off by default: asking
    // a driver for a temperature froze one laptop (SensorStops), so a new user turns them on knowingly.
    public bool MonitorTemperatures { get; set; }
    // The expanded page shows the internal drives' space, one line per physical drive (Storage); off, the drives are not read for it.
    public bool MonitorStorage { get; set; } = true;
    // The expanded page shows the whole machine's power draw with its curve, and the machine's own battery when it has one (PowerResolver,
    // BatteryModel); off, neither is read for it. The collapsed row's Power and Charge readings are chosen in its table.
    public bool MonitorPower { get; set; } = true;
    // The expanded page shows a line under memory and network with the frame rate of the program in front, its name and its display's
    // refresh rate (FrameRates). Off by default; read only while the page is open, and only where the user may read Windows' frame
    // events (the Performance Log Users group, or BrimDeck elevated).
    public bool MonitorFrames { get; set; }
    // The table of what the expanded page shows and in which order (ExpandedMonitor). A file saved before it has none: the table is then
    // the four switches above in the default order, so the page looks as it did, and follows those switches until a table is set.
    // Once set, the table is what the page follows and Normalize writes the four switches to match it, for older versions.
    [JsonPropertyName("ExpandedReadings"), JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    public List<ExpandedReading>? ExpandedTable { get => _expanded; set => _expanded = value; }
    // Whether the expanded page shows an item (the table, or the old switches before one is set).
    public bool ShowsExpanded(ExpandedItem item) => ExpandedReadings.Any(reading => reading.Item == item && reading.Visible);
    [JsonIgnore]
    public List<ExpandedReading> ExpandedReadings
    {
        get => _expanded ?? ExpandedMonitor.Defaults(MonitorProcesses, MonitorStorage, MonitorPower, MonitorFrames);
        set => _expanded = value;
    }
    // The notch and the capsule each switch the system readings on; what they show is shared.
    public bool NotchMonitor { get; set; }
    public bool CapsuleMonitor { get; set; }
    // The order of the quota rings, the title or lyric, the system readings, the equalizer and the clock, for the notch and the capsule each.
    public List<CompactPart> NotchOrder { get => _notchOrder; set => _notchOrder = CompactParts.Normalize(value); }
    public List<CompactPart> CapsuleOrder { get => _capsuleOrder; set => _capsuleOrder = CompactParts.Normalize(value); }
    // The order of the pages in the open panel's page switch, left to right.
    public List<DeckPage> PageOrder { get => _pageOrder; set => _pageOrder = DeckPages.Normalize(value); }
    // Whether the notch and the capsule widen to their content (CollapsedGeometry.Resolve). Resizing one by dragging an end turns
    // its own off, so the width set by hand stays.
    public bool NotchAutoWidth { get; set; } = true;
    // How much is kept in memory between uses (MemoryPlan, App.Memory.cs).
    private MemoryMode _memoryMode = MemoryMode.Balanced;
    public MemoryMode MemoryMode { get => _memoryMode; set => _memoryMode = Enum.IsDefined(value) ? value : MemoryMode.Balanced; }
    // The on/off switch MemoryMode replaced (SettingsMigrations.MemoryModeFromSwitch). Written to match the mode, for older versions.
    public bool TrimMemoryWhenIdle => MemoryMode == MemoryMode.Saver;
    public bool CapsuleAutoWidth { get; set; } = true;
    public GripDoubleClick GripDoubleClick { get; set; } = GripDoubleClick.AutoWidth;
    // What the collapsed readings showed before their table (CompactReadings). Kept to read older files and, written to match the
    // table (the preset it matches and the readings shown), for older versions.
    public CompactMonitorMode CompactMonitor { get; set; }
    public CompactMonitorItems CompactMonitorItems { get; set; } = CompactMonitorItems.Cpu | CompactMonitorItems.Memory | CompactMonitorItems.Download | CompactMonitorItems.Upload;
    // The collapsed readings in their order, each shown or not, with or without its figure, in its own color or the palette's.
    // Files saved before the table have none; they take it from CompactMonitor and CompactMonitorItems.
    public List<CompactReading> CompactReadings
    {
        get => _readings ??= Core.CompactMonitor.Readings(CompactMonitor, CompactMonitorItems);
        set => _readings = value;
    }
    public bool UsageAutoSync { get; set; } = true;
    // Read the old shared switch only during migration. New files store consent per app.
    [JsonPropertyName("LiveAccountQuota"), JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    public bool? LegacyLiveQuota { get; set; }
    // Older LumaDeck builds enabled OpenCode history by default. That setting is not an opt-in to show or query its quota.
    public bool ShowOpenCodeQuota { get; set; }
    public int LumaUsageVersion { get; set; }
    // The settings window's size when last closed, in DIPs, and whether it was maximized. Empty until it is closed once;
    // it opens at the default size then. The size is fitted to the screen the window opens on.
    public double? SettingsWindowWidth { get; set; }
    public double? SettingsWindowHeight { get; set; }
    public bool SettingsWindowMaximized { get; set; }
    // A quota that rises into the warning or critical level sends a level-1 notice (QuotaNotices).
    public bool QuotaAlerts { get; set; } = true;
    // Also reads the Claude Code and Codex CLI session records inside WSL distributions. Off by default: it starts stopped distributions.
    public bool IncludeWsl { get; set; }
    // Keep the history sources independent of the quota columns and compact rings.
    internal static readonly ProviderId[] LumaSources = [ProviderId.Codex, ProviderId.Antigravity, ProviderId.OpenCode];
    internal static AppEntry DefaultSource(ProviderId id) => new() { QuotaSource = id, UsageSource = id, Enabled = id != ProviderId.OpenCode };
    public List<AppEntry> Apps
    {
        get => _apps ??= LumaSources.Select(DefaultSource).ToList();
        set => _apps = value;
    }

    public bool ShowsSummary(CompactStyle style) => style switch { CompactStyle.Notch => NotchSummary, CompactStyle.Capsule => CapsuleSummary, _ => false };
    public bool ShowsMonitor(CompactStyle style) => style switch { CompactStyle.Notch => NotchMonitor, CompactStyle.Capsule => CapsuleMonitor, _ => false };
    public IReadOnlyList<CompactPart> CompactOrder(CompactStyle style) => style == CompactStyle.Capsule ? CapsuleOrder : NotchOrder;
    public void SetCompactOrder(CompactStyle style, IEnumerable<CompactPart> order) { if (style == CompactStyle.Notch) NotchOrder = [.. order]; else if (style == CompactStyle.Capsule) CapsuleOrder = [.. order]; }
    public bool CompactAutoWidth(CompactStyle style) => style switch { CompactStyle.Notch => NotchAutoWidth, CompactStyle.Capsule => CapsuleAutoWidth, _ => false };
    public void SetCompactAutoWidth(CompactStyle style, bool value) { if (style == CompactStyle.Notch) NotchAutoWidth = value; else if (style == CompactStyle.Capsule) CapsuleAutoWidth = value; }
    // The saved width of the notch or the capsule, or the line's length.
    public void SetCompactWidth(CompactStyle style, double width)
    {
        if (style == CompactStyle.Notch) NotchWidth = width; else if (style == CompactStyle.Capsule) CapsuleWidth = width; else LineLength = width;
    }
    [JsonIgnore] public bool IndicatorMayShow => Style == CompactStyle.Line || Maximized == WindowBehavior.Line || Borderless == WindowBehavior.Line
        || Exclusive == WindowBehavior.Line || Occupied == WindowBehavior.Line
        || FullscreenRules.Any(rule => rule.Maximized == WindowBehavior.Line || rule.Borderless == WindowBehavior.Line || rule.Exclusive == WindowBehavior.Line);
    // The style an indicator may open into (LineOpens), whose content is then wanted too; null when it opens the panel or cannot show.
    [JsonIgnore] public CompactStyle? IslandFromIndicator => !IndicatorMayShow ? null
        : LineOpens switch { IndicatorOpens.Capsule => CompactStyle.Capsule, IndicatorOpens.Notch => CompactStyle.Notch, _ => null };
    // The switched-on applications. Their quotas are read for the AI usage page or for the rings of the chosen compact
    // style; the two are shown independently, so either one keeps the data current.
    [JsonIgnore] public IReadOnlyList<AppEntry> ConfiguredApps => Apps.Where(app => app.Enabled).Take(AppPresets.MaximumShownApps).ToList();
    [JsonIgnore] public bool ShownAppsFull => ConfiguredApps.Count >= AppPresets.MaximumShownApps;
    [JsonIgnore] public bool QuotaWanted => UsagePage || ShowsSummary(Style) || IslandFromIndicator is { } island && ShowsSummary(island);
    [JsonIgnore] public IReadOnlyList<AppEntry> EnabledApps => QuotaWanted ? ConfiguredApps : [];
    public bool ShowsQuota(ProviderId id) => id is ProviderId.Codex or ProviderId.Antigravity || id == ProviderId.OpenCode && ShowOpenCodeQuota;
    [JsonIgnore] public IReadOnlyList<AppEntry> QuotaApps => EnabledApps.Where(app => ShowsQuota(app.QuotaSource)).ToList();
    [JsonIgnore] public IReadOnlySet<ProviderId> RequiredProviders => EnabledApps.SelectMany(app => new[] { app.QuotaSource, app.UsageSource }).ToHashSet();
    [JsonIgnore] public IReadOnlyList<ProviderId> StatisticsProviders => EnabledApps.Select(app => app.UsageSource).Distinct().ToList();
    [JsonIgnore] public double MinimumWidth => Math.Clamp(Math.Max(440, AppPresets.MinimumColumnWidth * Math.Max(1, ConfiguredApps.Count) + 40), 440, 1200);
    public (double Width, double Height) PresetSize(PanelSize size)
    {
        var (width, height) = PanelSizes.For(size);
        return (Math.Max(width, MinimumWidth), height);
    }
    // The quick size whose width and height equal the current ones, if any.
    [JsonIgnore] public PanelSize? CurrentPreset => Enum.GetValues<PanelSize>().Cast<PanelSize?>().FirstOrDefault(size => PresetSize(size!.Value) == (Width, Height));
    public IEnumerable<AppEntry> UnusedLogins(DeckSettings next)
    {
        var kept = next.Apps.Select(a => (a.QuotaSource, a.LoginKey)).ToHashSet();
        return Apps.Where(a => ProviderCatalog.HasLogin(a.QuotaSource) && !kept.Contains((a.QuotaSource, a.LoginKey)))
            .DistinctBy(a => (a.QuotaSource, a.LoginKey));
    }

    public AppEntry? Entry(ProviderId id) => Apps.FirstOrDefault(app => app.QuotaSource == id);
    public AppEntry? Entry(Guid instanceId) => Apps.FirstOrDefault(app => app.InstanceId == instanceId);
    public bool Enabled(ProviderId id) => RequiredProviders.Contains(id);
    public bool LiveQuotaEnabled(ProviderId id) => Entry(id)?.LiveQuota == true;
    public void SetLiveQuota(ProviderId id, bool enabled)
    {
        if (Entry(id) is { } app) app.LiveQuota = enabled;
    }
    public void SetEnabled(ProviderId id, bool enabled)
    {
        var entries = Apps.Where(app => app.QuotaSource == id || app.UsageSource == id).ToList();
        if (entries.Count == 0) { if (enabled) Apps.Add(new AppEntry { QuotaSource = id, UsageSource = id, LoginRevision = ProviderCatalog.HasLogin(id) ? Guid.NewGuid() : Guid.Empty, Enabled = !ShownAppsFull }); }
        else foreach (var entry in entries) entry.Enabled = enabled;
    }
    // The behavior a context calls for: the app's own rule first, where it chooses one for that context, and the global
    // rules everywhere else. The app is the one the context was detected for; a null app, as on the desktop, has no rule.
    // A background full screen has no rules of its own: backgroundKind, the way the window behind the foreground one fills
    // the screen (Maximized or Borderless), picks the rule, the app's own first and the global one after it, as if that
    // window were in front. Without a kind nothing fills the screen, and the panel stays as it is.
    public WindowBehavior Behavior(ScreenContext context, string? processName = null, string? imagePath = null,
        ScreenContext? backgroundKind = null)
    {
        var kind = context == ScreenContext.BackgroundFullscreen ? backgroundKind ?? ScreenContext.Desktop : context;
        if (processName is not null || imagePath is not null)
            foreach (var rule in FullscreenRules)
                if (ScreenPolicy.Matches(rule, processName, imagePath))
                {
                    var own = kind switch
                    {
                        ScreenContext.Maximized => rule.Maximized, ScreenContext.Borderless => rule.Borderless,
                        ScreenContext.Exclusive => rule.Exclusive, _ => null
                    };
                    if (own is { } choice) return choice;
                    break;
                }
        return kind switch
        {
            ScreenContext.Maximized => Maximized, ScreenContext.Borderless => Borderless,
            ScreenContext.Exclusive => Exclusive, ScreenContext.Occupied => Occupied, _ => WindowBehavior.Normal
        };
    }
    public DeckSettings Copy()
    {
        var copy = (DeckSettings)MemberwiseClone();
        copy._apps = _apps?.Select(app => app.Copy()).ToList();
        copy._readings = _readings?.Select(reading => reading?.Copy()!).ToList();
        copy._expanded = _expanded?.Select(reading => reading?.Copy()!).ToList();
        copy.ExpandedGridTiles = ExpandedGridTiles is null ? null : [.. ExpandedGridTiles];
        copy.ExpandedCardOrder = [.. ExpandedCardOrder ?? []];
        copy.MonitorCustomColors = (MonitorCustomColors ?? new()).Copy();
        copy._notchOrder = [.. _notchOrder]; copy._capsuleOrder = [.. _capsuleOrder]; copy._pageOrder = [.. _pageOrder];
        copy.ClockGradient = [.. ClockGradient ?? [.. ClockColors.Sunset]];
        copy.DisplayMonitors = [.. DisplayMonitors ?? []];
        copy.ThemeChoices = (ThemeChoices ?? []).ToDictionary(pair => pair.Key, pair => pair.Value.Copy());
        copy.FullscreenRules = FullscreenRules.Select(rule => rule with { }).ToList();
        return copy;
    }
    public void Normalize()
    {
        ThemeChoices = (ThemeChoices ?? []).Where(pair => pair.Value is not null && pair.Key.Length > 0).GroupBy(pair => PanelThemes.NormalizeId(pair.Key))
            .ToDictionary(group => group.Key, group =>
            {
                var choices = group.Last().Value;
                choices.Apps ??= []; choices.ClockGradient ??= []; choices.ClockCustomColor ??= ClockColors.DefaultCustom;
                if (!Enum.IsDefined(choices.ClockStyle)) choices.ClockStyle = ClockStyle.Minimal;
                return choices;
            });
        var seen = new HashSet<Guid>();
        Apps = Apps.Where(app => app is not null && ProviderCatalog.Sources.Contains(app.QuotaSource)).ToList();
        int shown = 0;
        foreach (var app in Apps)
        {
            // Rows switched on past the limit are kept with their settings but switched off.
            if (app.Enabled && ++shown > AppPresets.MaximumShownApps) app.Enabled = false;
            if (app.InstanceId == Guid.Empty || !seen.Add(app.InstanceId))
            {
                do { app.InstanceId = Guid.NewGuid(); } while (!seen.Add(app.InstanceId));
            }
            if (app.QuotaSource != ProviderId.Copilot) app.CopilotAccountId = "";
            app.Normalize();
        }
        if (!string.IsNullOrEmpty(CopilotAccountId))
        {
            foreach (var copilot in Apps.Where(a => a.QuotaSource == ProviderId.Copilot && a.LoginRevision == Guid.Empty))
                copilot.CopilotAccountId = CopilotAccountId;
            CopilotAccountId = "";
        }
        DeckPages.SetSize(this, DeckPage.Usage, Width, Height);
        PanelScale = PanelScales.Fit(PanelScale);
        CompactSurfaceTransparency = Math.Clamp(CompactSurfaceTransparency, 0, MaxSurfaceTransparency);
        ExpandedSurfaceTransparency = Math.Clamp(ExpandedSurfaceTransparency, 0, MaxSurfaceTransparency);
        CompactRimTransparency = Math.Clamp(CompactRimTransparency, 0, 100);
        ExpandedRimTransparency = Math.Clamp(ExpandedRimTransparency, 0, 100);
        CompactContentTransparency = Math.Clamp(CompactContentTransparency, 0, MaxContentTransparency);
        ExpandedContentTransparency = Math.Clamp(ExpandedContentTransparency, 0, MaxContentTransparency);
        if (!Enum.IsDefined(MonitorPalette)) MonitorPalette = MonitorPalette.Theme;
        MonitorCustomColors ??= new();
        MonitorCustomColors.Normalize();
        CompactWarningColor = AppPresets.NormalizeColor(CompactWarningColor) is { Length: > 0 } warning ? warning : null;
        CompactCriticalColor = AppPresets.NormalizeColor(CompactCriticalColor) is { Length: > 0 } critical ? critical : null;
        if (!Enum.IsDefined(MonitorTrafficPeriod)) MonitorTrafficPeriod = TrafficPeriod.Today;
        if (ProcessLimit is not (0 or 5 or 8 or 12)) ProcessLimit = 0;
        if (!Enum.IsDefined(MonitorSort)) MonitorSort = ProcessSort.Cpu;
        if (!Enum.IsDefined(MonitorMain)) MonitorMain = MonitorMain.Cpu;
        if (!Enum.IsDefined(MonitorGpuUsage)) MonitorGpuUsage = GpuUsageSource.Driver;
        MonitorGpu = string.IsNullOrWhiteSpace(MonitorGpu) ? null : MonitorGpu.Trim();
        MonitorGpuName = MonitorGpu is null || string.IsNullOrWhiteSpace(MonitorGpuName) ? null : MonitorGpuName.Trim();
        if (!Enum.IsDefined(CoreDisplay)) CoreDisplay = CoreDisplay.Auto;
        CoreMatrixColumns = CoreMatrix.NormalizeColumns(CoreMatrixColumns);
        if (ExpandedGridTiles is not null) ExpandedGridTiles = ExpandedGrid.Normalize(ExpandedGridTiles);
        ExpandedCardOrder = ExpandedCards.Normalize(ExpandedCardOrder);
        if (!Enum.IsDefined(CompactMonitor)) CompactMonitor = CompactMonitorMode.Full;
        CompactMonitorItems &= CompactMonitorItems.All;
        if (CompactMonitorItems == CompactMonitorItems.None) CompactMonitorItems = CompactMonitorItems.Cpu;
        if (_expanded is not null)
        {
            _expanded = ExpandedMonitor.Normalize(_expanded);
            (MonitorProcesses, MonitorStorage, MonitorPower, MonitorFrames) = ExpandedMonitor.Switches(_expanded);
        }
        CompactReadings = Core.CompactMonitor.Normalize(CompactReadings);
        Core.CompactMonitor.MoveColors(this);
        CompactMonitor = Core.CompactMonitor.Preset(CompactReadings) ?? CompactMonitorMode.Custom;
        CompactMonitorItems = Core.CompactMonitor.Shown(CompactReadings);
        if (!Enum.IsDefined(ClockStyle)) ClockStyle = ClockStyle.Minimal;
        if (!Enum.IsDefined(ClockColor)) ClockColor = ClockColor.White;
        if (!Enum.IsDefined(ClockDatePosition)) ClockDatePosition = ClockDatePosition.Right;
        if (!Enum.IsDefined(ClockDateFormat)) ClockDateFormat = ClockDateFormat.MonthDaySlash;
        if (!Enum.IsDefined(ClockWeekday)) ClockWeekday = ClockWeekday.After;
        ClockCustomColor = AppPresets.NormalizeColor(ClockCustomColor) is { Length: > 0 } custom ? custom : ClockColors.DefaultCustom;
        var stops = (ClockGradient ?? []).Select(AppPresets.NormalizeColor).ToList();
        ClockGradient = stops.Count == 3 && stops.All(stop => stop.Length > 0) ? stops : [.. ClockColors.Sunset];
        if (!Enum.IsDefined(DefaultPage)) DefaultPage = DefaultDeckPage.Last;
        if (!Enum.IsDefined(LastPage)) LastPage = DeckPage.Usage;
        OpenDelay = Math.Clamp(OpenDelay, 0, 2000);
        CloseDelay = Math.Clamp(CloseDelay, 0, 2000);
        AnimationDuration = Math.Clamp(AnimationDuration, 100, 1000);
        if (!Enum.IsDefined(Theme)) Theme = SettingsTheme.System;
        PanelTheme = PanelThemes.NormalizeId(PanelTheme) is { Length: > 0 } panelTheme ? panelTheme : PanelThemes.Dark;
        // "system" or two valid, different times; anything else keeps the theme's own choice.
        ThemeDaylight = PanelThemes.NormalizeDaylightSetting(ThemeDaylight);
        Language = Loc.Normalize(Language);
        TimeZone = DeckTime.Normalize(TimeZone);
        UiFont = UiFonts.Normalize(UiFont);
        if (!Enum.IsDefined(Style)) Style = CompactStyle.Line;
        if (Style != CompactStyle.Line) ShapeStyle = Style;
        else if (ShapeStyle is not (CompactStyle.Notch or CompactStyle.Capsule)) ShapeStyle = CompactStyle.Notch;
        static double Fit(double value, double min, double max, double fallback) => double.IsFinite(value) ? Math.Clamp(value, min, max) : fallback;
        static double Offset(double value) => Fit(value, -CollapsedLimits.OffsetLimit, CollapsedLimits.OffsetLimit, CollapsedLimits.OffsetDefault);
        NotchWidth = Fit(NotchWidth, CollapsedLimits.NotchWidthMin, CollapsedLimits.NotchWidthMax, CollapsedLimits.NotchWidthDefault);
        NotchHeight = Fit(NotchHeight, CollapsedLimits.NotchHeightMin, CollapsedLimits.NotchHeightMax, CollapsedLimits.NotchHeightDefault);
        NotchOffsetX = Offset(NotchOffsetX);
        if (!Enum.IsDefined(NotchEdge)) NotchEdge = ScreenEdge.Top;
        if (!Enum.IsDefined(LineEdge)) LineEdge = ScreenEdge.Top;
        if (!Enum.IsDefined(LineOpens)) LineOpens = IndicatorOpens.Panel;
        if (NotchAnchor is { } notchAnchor && !Enum.IsDefined(notchAnchor)) NotchAnchor = null;
        if (LineAnchor is { } lineAnchor && !Enum.IsDefined(lineAnchor)) LineAnchor = null;
        if (!Enum.IsDefined(GripDoubleClick)) GripDoubleClick = GripDoubleClick.AutoWidth;
        CapsuleWidth = Fit(CapsuleWidth, CollapsedLimits.CapsuleWidthMin, CollapsedLimits.CapsuleWidthMax, CollapsedLimits.CapsuleWidthDefault);
        CapsuleHeight = Fit(CapsuleHeight, CollapsedLimits.CapsuleHeightMin, CollapsedLimits.CapsuleHeightMax, CollapsedLimits.CapsuleHeightDefault);
        CapsuleOffsetX = Offset(CapsuleOffsetX);
        CapsuleTop = Fit(CapsuleTop, CollapsedLimits.CapsuleTopMin, CollapsedLimits.CapsuleTopMax, CollapsedLimits.CapsuleTopDefault);
        LineLength = Fit(LineLength, CollapsedLimits.LineLengthMin, CollapsedLimits.LineLengthMax, CollapsedLimits.LineLengthDefault);
        LineThickness = CollapsedGeometry.RoundLineThickness(LineThickness);
        LineTop = Fit(LineTop, CollapsedLimits.LineTopMin, CollapsedLimits.LineTopMax, CollapsedLimits.LineTopDefault);
        LineOffsetX = Offset(LineOffsetX);
        if (!Enum.IsDefined(Maximized)) Maximized = WindowBehavior.Line;
        if (!Enum.IsDefined(Borderless)) Borderless = WindowBehavior.Hide;
        if (!Enum.IsDefined(Exclusive)) Exclusive = WindowBehavior.Hide;
        if (!Enum.IsDefined(Occupied)) Occupied = WindowBehavior.Line;
        if (!Enum.IsDefined(Display)) Display = DisplayPlacement.Primary;
        // A file saved before MouseWheel had the page switch turned off as MouseWheelPages = false.
        if (MouseWheelPages is false) MouseWheel = MouseWheelAction.None;
        MouseWheelPages = null;
        if (!Enum.IsDefined(MouseWheel)) MouseWheel = MouseWheelAction.Pages;
        // A file saved before app rules carried plain exceptions: each becomes a rule that keeps the panel's own style in
        // all three contexts, which is what an exception did.
        if (FullscreenExceptions is { Count: > 0 } legacy)
        {
            var carried = legacy.Where(entry => entry is not null)
                .Select(entry => new FullscreenRule(ScreenPolicy.NormalizeName(entry.Name), ScreenPolicy.NormalizePath(entry.Path))
                    { Maximized = WindowBehavior.Normal, Borderless = WindowBehavior.Normal, Exclusive = WindowBehavior.Normal });
            FullscreenRules = carried.Concat(FullscreenRules ?? []).ToList();
            FullscreenExceptions = [];
        }
        // A path-only entry takes its name from the executable, so it can also be matched when the path cannot be read.
        FullscreenRules = (FullscreenRules ?? []).OfType<FullscreenRule>()
            .Select(r => new FullscreenRule(ScreenPolicy.NormalizeName(r.Name), ScreenPolicy.NormalizePath(r.Path))
                { Maximized = Valid(r.Maximized), Borderless = Valid(r.Borderless), Exclusive = Valid(r.Exclusive) })
            .Select(r => r.Name.Length == 0 && r.Path.Length > 0 ? r with { Name = System.IO.Path.GetFileNameWithoutExtension(r.Path) } : r)
            .Where(r => r.Name.Length > 0 || r.Path.Length > 0)
            .DistinctBy(ScreenPolicy.Key, StringComparer.OrdinalIgnoreCase)
            .Take(AppPresets.MaximumFullscreenExceptions).ToList();
        static WindowBehavior? Valid(WindowBehavior? choice) => choice is null || Enum.IsDefined(choice.Value) ? choice : null;
        DisplayMonitors = (DisplayMonitors ?? []).OfType<ChosenDisplay>().Where(d => !string.IsNullOrWhiteSpace(d.Id))
            .Select(d => d with { Id = d.Id.Trim(), Name = (d.Name ?? "").Trim() }).DistinctBy(d => d.Id).ToList();
        if (Display == DisplayPlacement.Chosen && DisplayMonitors.Count == 0) Display = DisplayPlacement.Primary;
    }
}

// The saved settings could not be read and could not be copied aside either (SettingsStore.KeepUnreadable). Starting with defaults
// would replace the only copy at the first save, so BrimDeck asks to try again or exits with the file unchanged.
public sealed class SettingsKeepException(string path, Exception reason, Exception inner) : IOException(inner.Message, inner)
{
    public string FilePath { get; } = path;
    public Exception Reason { get; } = reason;
}

// appVersion is the running application's version; it defaults to the entry assembly's version.
// settings.json holds the settings of the newest version that saved it, plus "Snapshots": the settings each earlier
// version last saved, keyed by version. Upgrading keeps the older version's settings there; a downgraded BrimDeck reads
// and saves only its own snapshot, so the newer version's settings stay as they were.
public sealed class SettingsStore(string directory)
{
    public string DirectoryPath { get; } = directory;
    public string FilePath => Path.Combine(DirectoryPath, "settings.json");
    // Worded when shown, in the language the loaded settings choose.
    private Func<string>? _loadWarning;
    public string? LoadWarning => _loadWarning?.Invoke();
    // True when the last Load found no settings file, or none it could understand, and returned defaults.
    public bool IsFirstStart { get; private set; }
    public bool MigratedStyle { get; private set; }
    public bool MigratedUsage { get; private set; }
    private const int UsageVersion = 2;

    public DeckSettings Load()
    {
        IsFirstStart = !File.Exists(FilePath);
        DeckSettings settings = new() { Language = "zh-CN", QuotaRingRemaining = true, NotchMonitor = true, CapsuleMonitor = true,
            CompactMonitor = CompactMonitorMode.Custom, CompactMonitorItems = CompactMonitorItems.Cpu | CompactMonitorItems.Memory };
        if (!IsFirstStart)
        {
            try { settings = JsonSerializer.Deserialize<DeckSettings>(File.ReadAllText(FilePath)) ?? throw new JsonException(); }
            catch (JsonException)
            {
                File.Copy(FilePath,FilePath + ".bad-" + DateTime.UtcNow.Ticks);
                _loadWarning = () => "设置无法读取，已备份后恢复默认。";
            }
        }
        // The first Lite build had no collapsed-style selector. Upgrade it once.
        // Newer versions must remember an explicit choice, including the original notch.
        MigratedStyle = settings.AppVersion == "1.4.4-lite.1";
        if (MigratedStyle)
        {
            settings.Style = CompactStyle.Line;
            settings.LineEdge = ScreenEdge.Top;
            settings.LineOpens = IndicatorOpens.Panel;
            settings.ClickToExpand = false;
        }
        MigratedUsage = settings.LumaUsageVersion < UsageVersion;
        if (MigratedUsage)
        {
            if (settings.LumaUsageVersion < 1) settings.UsageAutoSync = true;
            bool granted = settings.LumaUsageVersion == 1 && settings.LegacyLiveQuota == true;
            // v1 enabled all three histories by default and recorded no opt-in for history alone.
            // Keep custom source combinations and explicit OpenCode quota selections.
            if (!settings.ShowOpenCodeQuota && DeckSettings.LumaSources.All(id => settings.Entry(id)?.Enabled == true))
                settings.SetEnabled(ProviderId.OpenCode, false);
            // Never give a newly added source permission from an old shared switch.
            foreach (var app in settings.Apps)
                app.LiveQuota = granted && app.Enabled && settings.ShowsQuota(app.Id);
            settings.LumaUsageVersion = UsageVersion;
        }
        settings.LegacyLiveQuota = null;
        settings.Apps = DeckSettings.LumaSources.Select(id => settings.Entry(id) is { } app && app.UsageSource == id ? app :
            DeckSettings.DefaultSource(id)).ToList();
        settings.Normalize();
        return settings;
    }
    public string Serialize(DeckSettings settings)
    {
        settings.AppVersion = ApplicationVersion.Current.ToString();
        settings.LumaUsageVersion = Math.Max(UsageVersion, settings.LumaUsageVersion);
        return JsonSerializer.Serialize(settings, new JsonSerializerOptions {WriteIndented=true, IgnoreReadOnlyProperties=true});
    }
    public void Save(DeckSettings settings) => Write(Serialize(settings));
    public void Write(string text)
    {
        Directory.CreateDirectory(DirectoryPath);
        var temporary = FilePath + ".tmp";
        File.WriteAllText(temporary, text);
        File.Move(temporary, FilePath, true);
    }
}
