// BrimDeck Lite | adapted from BrimDeck v1.4.4 for personal use.
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Documents;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using BrimDeck.Core;
using BrimDeck.Native;

namespace BrimDeck;
public partial class MainWindow
{
    private GlideCarousel? _quotaCarousel;
    private TimeSpan _quotaElapsed;
    // The readings' carousel while they are wider than their region, and its place in the cycle across rebuilds.
    private ReadingsCarousel? _stripCarousel;
    private TimeSpan _stripElapsed;
    private sealed record CompactSlot(FrameworkElement Element, double Room, double Inset, double Edge);
    private Dictionary<object, CompactSlot> _compactSlots = [];
    private void RenderCompactRow(Grid? retained = null)
    {
        // The collapsed shape gives the row's width in DIPs and the height scale; every size below follows from them.
        bool sameShape = Collapsed == _compactRendered;
        var shape = Collapsed; _compactRendered = shape;
        double scale = CompactMusicLayout.SafeScale(shape.Scale);
        double contentWidth = CompactContentWidth(shape);
        double dpi = VisualTreeHelper.GetDpi(this).DpiScaleX;

        const bool media = false, showCover = false, equalizer = false, steadyText = false;
        const double fixedFace = 0, leastFace = 0;
        var apps = _app.UsageEnabled && Settings.ShowsSummary(EffectiveStyle) ? Settings.QuotaApps : [];
        var previousStrip = _compactStrip;
        var previousQuotaCarousel = _quotaCarousel;
        var previousStripCarousel = _stripCarousel;
        if (retained is not null)
        {
            if (_quotaCarousel is not null) _quotaElapsed = _quotaCarousel.Elapsed;
            if (_stripCarousel is not null) _stripElapsed = _stripCarousel.Elapsed;

            _compactStrip = null;
            _quotaCarousel = null; _stripCarousel = null;
        }
        var strip = Settings.ShowsMonitor(EffectiveStyle) ? new MonitorStrip(Settings.CompactReadings, MonitorThemeColors.Strip(Settings, Look), scale,
            apps.Count == 0, _stripPresence, dpi, _stripUnavailable = _stripAdmission.Hidden, _stripAdmission, coreDisplay: Settings.CoreDisplay, free: Settings.MonitorShowFree, matrixColumns: Settings.CoreMatrixColumns,
                coreCount: _app.Monitor?.Latest?.Cpu.OrDefault?.Cores.Count ?? 0) : null;
        _stripLayout = _stripAdmission.Layout;
        // Readings that do not fit scroll through a window of whole readings, as the rings do (CompactSpacing.Window).
        double ringDiameter = QuotaRing.Diameter(Settings.QuotaRingStyle);
        var layout = CompactMusicLayout.Calculate(contentWidth, scale, media, apps.Count, false, fixedFace, strip?.PreferredWidth ?? 0, equalizer, 0, showCover, ringDiameter);
        double detailGap = Settings.ShowsQuotaDetails ? Math.Round(12 * layout.Scale) : layout.RingGap;
        var quotaStrip = Settings.ShowsQuotaDetails && apps.Count > 0
            ? new QuotaStrip(QuotaDetailItems(apps), layout, detailGap, dpi, Look) : null;
        var steadyQuotaStrip = quotaStrip;
        int steadyRings = apps.Count;
        double wanted = CompactMusicLayout.NaturalWidth(scale, media, steadyRings, steadyText, fixedFace, strip?.PreferredWidth ?? 0, dpi, equalizer, 0, showCover, ringDiameter, ringsWidth: steadyQuotaStrip?.PreferredWidth ?? 0);
        var readingWidths = strip?.ItemWidths() ?? [];
        double requiredRing = steadyQuotaStrip is not null ? layout.RingSize
            : steadyRings > 0 ? CompactMusicLayout.RingSizeFor(ringDiameter, scale) : 0;
        double required = CompactMusicLayout.RequiredWidth(scale, media, steadyText, leastFace,
            requiredRing, CompactSpacing.Minimum(readingWidths, strip?.Gap ?? 0), equalizer, 0, showCover);
        if (double.IsNaN(_compactWanted) || Math.Abs(wanted - _compactWanted) > .5 || Math.Abs(required - _compactRequired) > .5)
        { _compactWanted = wanted; _compactRequired = required; QueueCompactFit(); }
        double row = layout.RowHeight, unit = CompactMusicLayout.Gap(scale);
        var grid = retained ?? new Grid();
        grid.Width = SnapDown(contentWidth, dpi);
        grid.Height = row;
        var next = new Dictionary<object, CompactSlot>();
        IReadOnlyList<double> ringWidths = quotaStrip is not null ? quotaStrip.ItemWidths : apps.Select(_ => layout.RingSize).ToList();
        bool hasRings = ringWidths.Count > 0, hasReadings = readingWidths.Count > 0;

        double pool = SnapDown(contentWidth,dpi) - (hasRings && hasReadings ? unit : 0);
        double ringGap = quotaStrip is not null ? detailGap : layout.RingGap;
        double readingMinimum = CompactSpacing.Minimum(readingWidths, strip?.Gap ?? 0);
        IReadOnlyList<double> ringSlots = quotaStrip is null ? ringWidths
            : CompactSpacing.DetailSlots(ringWidths, ringGap, layout.RingSize, pool, readingMinimum);
        var (rings, readings) = CompactSpacing.Share(ringSlots, ringGap, readingWidths, strip?.Gap ?? 0, pool);
        if (quotaStrip is not null && ringSlots != ringWidths && rings.Window > 0)
            rings.Travel = Math.Max(0, quotaStrip.PreferredWidth - rings.Window);
        // While the surface is dragged the windows take the room as it comes, an item cut at the edge, and ease back to whole items
        // when it settles (MainWindow.CompactFlow.cs): the row follows the pointer as 1.2.1's did, with no jump per item.
        double flow = CompactFlow();
        double ringCut = 0, readingCut = 0;
        if (flow <= 0) { _restRings = rings.Window; _restReadings = readings.Window; _restHeld = true; }
        else
        {
            var live = CompactSpacing.ShareFlowing(ringSlots, ringGap, readingWidths, strip?.Gap ?? 0, pool);
            // While the flow rises the windows start from those of the rest; while it falls, from the whole items of the width it stopped at.
            bool rising = FlowRising;
            if (!rising) _restHeld = false;
            else if (!_restHeld) { _restRings = rings.Window; _restReadings = readings.Window; _restHeld = true; }
            (int Count, double Window, int Gaps, double Travel) Blend((int Count, double Window, int Gaps, double Travel) whole, (int Count, double Window, int Gaps, double Travel) now, double rest)
                => (now.Count, RowFlow.Window(rising && rest >= 0 ? rest : whole.Window, now.Window, flow), 0, 0);
            rings = Blend(rings, live.First, _restRings); readings = Blend(readings, live.Second, _restReadings);
            ringCut = CompactSpacing.CutFade(ringWidths, ringGap, rings.Window, Math.Min(layout.RingEdge, unit));
            readingCut = CompactSpacing.CutFade(readingWidths, strip?.Gap ?? 0, readings.Window, Math.Min(Snap(layout.TextEdge, dpi), unit));
        }
        var shown = new List<(object Part, CompactSpacing.Part Size)>();
        foreach (var part in Settings.CompactOrder(EffectiveStyle))
        {
            if (part == CompactPart.Rings && rings.Window > 0) shown.Add((part, new(rings.Window)));
            else if (part == CompactPart.Monitor && readings.Window > 0) shown.Add((part, new(readings.Window)));
        }

        var place = CompactSpacing.Arrange([.. shown.Select(entry => entry.Size)], -1, 0, 0, grid.Width, unit, scale, dpi, 0);
        bool animate = Animates;
        for (int i = 0; i < shown.Count; i++)
        {
            double left = place.Left[i], room = place.Room[i];
            FrameworkElement element;
            object part = shown[i].Part;
            double edge = part switch
            {
                CompactPart.Rings => Math.Min(layout.RingEdge, place.Gap),
                CompactPart.Monitor => Math.Min(Snap(layout.TextEdge, dpi), place.Gap),
                _ => 0
            };
            if (retained is not null
                && _compactSlots.TryGetValue(part, out var old) && old.Room == room && old.Edge == edge
                && old.Element.RenderTransform.Value.IsIdentity && flow == 0)
            {
                // Restore the live references used by hit testing, clocks and incoming readings. A
                // different window or edge fade needs a different carousel even with the same data.
                switch (part)
                {
                    case CompactPart.Rings: _quotaCarousel = previousQuotaCarousel; break;
                    case CompactPart.Monitor: _compactStrip = previousStrip; _stripCarousel = previousStripCarousel; break;
                }
                var margin = old.Element.Margin;
                old.Element.Margin = new Thickness(old.Inset + left, margin.Top, margin.Right, margin.Bottom);
                next.Add(part, old);
                continue;
            }
            switch (part)
            {
                case CompactPart.Rings when quotaStrip is not null:
                    if (rings.Travel > 0 || ringCut > 0 || flow > 0 && quotaStrip.PreferredWidth > rings.Window + .5)
                    {
                        if (quotaStrip.Items.Count == 1)
                        {
                            element = QuotaStrip.CreatePinnedRow(quotaStrip.Items[0], layout, dpi, rings.Window, Math.Min(layout.RingEdge, place.Gap), _quotaElapsed, animate, ringCut, Look, out var pinned);
                            _quotaCarousel = pinned;
                        }
                        else
                        {
                            var carousel = new ReadingsCarousel(quotaStrip, rings.Window, rings.Travel, Math.Min(layout.RingEdge, place.Gap), _quotaElapsed, animate, ringCut);
                            _quotaCarousel = carousel;
                            element = carousel;
                        }
                    }
                    else
                        element = CompactRegion(quotaStrip, room, quotaStrip.PreferredWidth, quotaStrip.RowHeight, row, RegionAnchor.Left, dpi);
                    break;
                case CompactPart.Rings:
                    element = _quotaCarousel = new QuotaCarousel(QuotaRings(apps), layout.RingSize, layout.RingThickness, layout.RingScale, layout.RingGap, rings.Count, Math.Min(layout.RingEdge, place.Gap), _quotaElapsed, animate,
                        flow > 0 ? rings.Window : null, ringCut, rowHeight: row); break;
                default:
                    // The readings that fit stand still; more scroll through the window. Either way they need sampling.
                    strip!.Margin = new Thickness(0); _compactStrip = strip;
                    // The fades lie over the gaps beside the window, no wider than those.
                    // A window narrower than the readings clips them from their start; the strip alone, narrower than what it draws, would
                    // show the middle of them (centred).
                    if (readings.Travel > 0 || readingCut > 0 || flow > 0 && strip.PreferredWidth > readings.Window + .5) element = _stripCarousel = new ReadingsCarousel(strip, readings.Window, readings.Travel, Math.Min(Snap(layout.TextEdge, dpi), place.Gap), _stripElapsed, animate, readingCut);
                    else { strip.Width = room; element = strip; }
                    break;
            }
            // What the part opens the panel on when the pointer is at it (HoverPartAt, MainWindow.Hover.cs).
            element.Tag = HoverPartOf(shown[i].Part);
            element.SetValue(CompactPartOfProperty, shown[i].Part);
            // The carousels' fades lie outside their window (a negative margin); the margin puts the window at its place. Down the
            // row every part's midline is put on the row's, a whole device pixel below its top (CompactLine): the parts place their
            // marks and their text against that one line, whatever their own heights.
            bool sized = double.IsFinite(element.Height);
            next.Add(part, new(element, room, element.Margin.Left, edge));
            element.Margin = new Thickness(element.Margin.Left + left, sized ? CompactLine.Top(row, element.Height, dpi) : 0, element.Margin.Right, 0);
            element.HorizontalAlignment = HorizontalAlignment.Left; element.VerticalAlignment = sized ? VerticalAlignment.Top : VerticalAlignment.Center;
        }
        if (previousQuotaCarousel != _quotaCarousel) previousQuotaCarousel?.SetRunning(false, false);
        if (previousStripCarousel != _stripCarousel) previousStripCarousel?.SetRunning(false, false);
        foreach (var (part, old) in _compactSlots)
            if (!ReferenceEquals(next.GetValueOrDefault(part), old)) grid.Children.Remove(old.Element);
        for (int i = 0; i < shown.Count; i++)
        {
            var element = next[shown[i].Part].Element;
            if (element.Parent is not null) continue;
            grid.Children.Insert(i, element);
            if (retained is not null && !_compactSlots.ContainsKey(shown[i].Part)) ArriveCompactPart(element);
        }
        _compactSlots = next;
        if (retained is null) CompactRings.Children.Add(grid);

        UpdateQuotaCarousel();
        if (previousStrip != _compactStrip) _stripShowing = false;
        UpdateMonitorDemand();
    }
    // A part the row did not show before fades in. One that was there and is only built again takes the old one's place at once:
    // fading in from nothing, the agents' and the notices' icons blinked at each change that had waited for a motion to end.
    private void ArriveCompactPart(FrameworkElement element)
    {
        if (_compactDeferred && !_contentResize && Animates && SurfaceOnScreen && !_expanded)
            element.BeginAnimation(OpacityProperty, new OpacityFade(0, 1, TimeSpan.FromMilliseconds(RowFadeMs))
                { EasingFunction = Soft.Out, FillBehavior = FillBehavior.Stop });
    }
    private (IReadOnlyList<double?> Shares, string Color, string Tip, string Letter, bool Stale)[] QuotaRings(IReadOnlyList<AppEntry> apps) => apps.Select(entry =>
    {
        var snapshot = DashboardUsage.Quota(entry, Snapshots);
        var ring = QuotaRing.For(snapshot, entry, Settings.QuotaRingStyle, Settings.QuotaRingRemaining);
        // The display name (AppEntry.Name: the name the user gave the application, else the source's own), so a renamed application's letter follows.
        // A reading of the previous run (UsageLastSeen) shows dimmed, and its tip says when it was read.
        bool stale = snapshot.LastSeenAt is not null;
        return (ring.Shares, Look.QuotaTheme(entry), entry.Name + " · " + ring.Detail + (snapshot.LastSeenAt is { } seen ? " · " + UsageLastSeen.Label(seen, DateTimeOffset.Now) : ""), CompactMusicLayout.RingLetterFor(Settings.QuotaRingLetters, entry.Name), stale);
    }).ToArray();

    private string _compactResetState = "";
    private string CompactResetSignature(IReadOnlyList<AppEntry> apps, DateTimeOffset now)
        => string.Join('\n', apps.SelectMany(entry => QuotaRing.DetailMetrics(DashboardUsage.Quota(entry, Snapshots), entry, Settings.QuotaRingStyle))
            .Select(metric => QuotaRing.CompactReset(metric.ResetAt, now)));

    private bool CompactResetsChanged()
    {
        if (!Settings.ShowsSummary(EffectiveStyle) || !Settings.ShowsQuotaDetails || !Settings.QuotaRingResets || EffectiveStyle == CompactStyle.Line)
            return false;
        string state = CompactResetSignature(Settings.QuotaApps, DateTimeOffset.Now);
        if (state == _compactResetState) return false;
        _compactResetState = state;
        return true;
    }

    private IReadOnlyList<QuotaStripItem> QuotaDetailItems(IReadOnlyList<AppEntry> apps)
    {
        var now = DateTimeOffset.Now;
        bool showLabel = Settings.QuotaRingLabels, showFigure = Settings.WritesQuotaFigure, showReset = Settings.QuotaRingResets, ringless = !Settings.ShowsQuotaRings;
        if (showReset) _compactResetState = CompactResetSignature(apps, now);
        return apps.Select(entry =>
        {
            var snapshot = DashboardUsage.Quota(entry, Snapshots);
            var ring = QuotaRing.For(snapshot, entry, Settings.QuotaRingStyle, Settings.QuotaRingRemaining);
            bool stale = snapshot.LastSeenAt is not null;
            string tip = entry.Name + " · " + ring.Detail + (snapshot.LastSeenAt is { } seen ? " · " + UsageLastSeen.Label(seen, now) : "");
            string name = Settings.WritesQuotaName ? entry.Name : "";
            string? lastGroup = null;
            var details = new List<QuotaDetailEntry>();
            foreach (var metric in QuotaRing.DetailMetrics(snapshot, entry, Settings.QuotaRingStyle))
            {
                string group = QuotaRing.GroupName(metric.Label);
                bool sameGroup = group.Length > 0 && string.Equals(group, lastGroup, StringComparison.Ordinal);
                lastGroup = group;
                var detail = new QuotaDetailEntry(
                    showLabel ? QuotaRing.CompactMetricLabel(metric, omitGroup: sameGroup) : "",
                    showFigure ? QuotaRing.MetricFigure(metric, entry, Settings.QuotaRingRemaining) : "",
                    showReset ? QuotaRing.CompactReset(metric.ResetAt, now) : "");
                if (detail.Any) details.Add(detail);
            }
            // Without a ring, an application with nothing of what is chosen to write (no reset time, say) is written by its name,
            // so it does not drop out of the row.
            if (ringless && name.Length == 0 && details.Count == 0) name = entry.Name;
            return new QuotaStripItem(ring.Shares, Look.QuotaTheme(entry), tip, CompactMusicLayout.RingLetterFor(Settings.QuotaRingLetters, entry.Name), stale, name, details, ringless);
        }).ToArray();
    }
    // The carousel runs its own timer and WPF animation; it only needs to know when it may move.
    private void UpdateQuotaCarousel()
    {
        bool running = !_expanded && SurfaceOnScreen;
        _quotaCarousel?.SetRunning(running, _pointerInside);
        _stripCarousel?.SetRunning(running, _pointerInside);
        _columnCarousel?.SetRunning(running, _pointerInside);
        foreach (var reading in _columnReadings) reading.SetRunning(running, _pointerInside);
        foreach (var carousel in _columnQuotaCarousels.Values) carousel.SetRunning(running, _pointerInside);
    }
}
