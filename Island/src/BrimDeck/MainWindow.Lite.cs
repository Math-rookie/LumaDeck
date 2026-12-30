// BrimDeck Lite | controls for the original BrimDeck toolbar and usage rows.
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using BrimDeck.Core;

namespace BrimDeck;

public partial class MainWindow
{
    // As in the original ExpandPinned action, pinning lasts until the panel is closed.
    private bool _expandPinned;
    internal void ToggleByKey()
    {
        if (_preview || Resizing) return;
        _hover.Stop();
        SetExpanded(!_expanded, keyboard: true);
        if (!_expanded) return;
        _expandPinned = true;
        _leave.Stop();
        WatchOutsidePress(false);
        PaintPin();
    }
    private void PinButton_Click(object sender, RoutedEventArgs e)
    {
        if (!_expanded || _preview) return;
        _expandPinned = !_expandPinned;
        _leave.Stop();
        WatchOutsidePress(false);
        PaintPin();
        if (!_expandPinned && !_pointerInside) PointerChanged(false);
    }
    private void PaintPin()
    {
        PinButton.Content = _expandPinned ? "\uE77A" : "\uE718";
        PinButton.ToolTip = _expandPinned ? "取消固定展开 · Esc 收起" : "临时固定展开";
        AutomationProperties.SetName(PinButton, (string)PinButton.ToolTip);
        if (_expandPinned) PinButton.SetResourceReference(ForegroundProperty, "PanelPrimary");
        else PinButton.ClearValue(ForegroundProperty);
    }

    private void OpenAllUsage(int days, bool chart)
    {
        _modelApps.Clear();
        _modelApps.UnionWith(Settings.StatisticsProviders);
        _knownModelApps.Clear();
        _knownModelApps.UnionWith(_modelApps);
        _days = days;
        _customRange = null;
        _historyStart = null;
        _modelChart = chart;
        _trendCost = chart;
        _trendHourly = days == 1;
        ResetModelScroll();
        ShowModelDetails(true);
    }

    private bool _aiOnly;
    private (int Theme, bool Ai)? _filterBuilt;
    private void FilterProcesses(bool ai)
    {
        if (_aiOnly == ai) return;
        _aiOnly = ai;
        RenderMonitor();
    }
    private void RefreshProcessFilter()
    {
        ProcessFilter.Visibility = IsProcesses ? Visibility.Visible : Visibility.Collapsed;
        if (!IsProcesses || _filterBuilt == (Look.Generation, _aiOnly)) return;
        _filterBuilt = (Look.Generation, _aiOnly);
        ProcessFilter.Children.Clear();
        ProcessFilter.Children.Add(Segmented([
            new SegmentItem("全部", "全部进程", !_aiOnly, () => FilterProcesses(false)),
            new SegmentItem("AI 应用", "按程序名称筛选 AI 客户端和命令行工具", _aiOnly, () => FilterProcesses(true))],
            12, 22, 8, centerText: true, glide: "processFilter"));
    }

    private void RefreshLiteToolbar()
    {
        PaintPin();
        RefreshProcessFilter();
        bool usage = _app.UsageEnabled && IsUsagePage && Settings.UsagePage && Settings.StatisticsProviders.Count > 0;
        ModelChartButton.Visibility = usage ? Visibility.Visible : Visibility.Collapsed;
        AIUsageButton.ToolTip = usage && !_details ? "AI 用量 · 再次点击查看全部明细" : "AI 用量";
        TickResetLabels();
        if (!usage || _details) return;

        ModelChartButton.ClearValue(ForegroundProperty);
        ModelChartButton.ToolTip = "全部应用 · 七日费用与 Token 趋势";
        AutomationProperties.SetName(ModelChartButton, (string)ModelChartButton.ToolTip);
    }

    // Only tick the visible quota labels. The original minute refresh still owns the
    // quota bars, pace calculations and the change of day.
    private readonly List<(TextBlock Label, DateTimeOffset Reset)> _resetLabels = [];
    internal static string ResetCountdown(TimeSpan t)
    {
        if (t <= TimeSpan.Zero) return "待重置";
        var left = TimeSpan.FromSeconds(Math.Ceiling(t.TotalSeconds));
        return left.Days > 0 ? $"{left.Days} 天 {left.Hours:00}:{left.Minutes:00} 后"
            : $"{left.Hours:00}:{left.Minutes:00}:{left.Seconds:00} 后";
    }
    private void TickResetLabels()
    {
        if (!_expanded || !IsUsagePage || _details || _resetLabels.Count == 0)
        {
            _seconds.Stop();
            return;
        }
        var now = DateTimeOffset.Now;
        foreach (var (label, reset) in _resetLabels) label.Text = ResetCountdown(reset - now);
        if (!_seconds.IsEnabled) _seconds.Start();
    }
}
