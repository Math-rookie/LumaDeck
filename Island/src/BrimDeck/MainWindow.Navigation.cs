// BrimDeck Lite | adapted from BrimDeck v1.4.4 for personal use.
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using BrimDeck.Core;

namespace BrimDeck;

public partial class MainWindow
{
    private DeckPage _page;

    // The page on screen: the chosen one while it is shown, otherwise the one DeckPages falls back to.
    internal DeckPage CurrentPage => DeckPages.Resolve(Settings, _page);
    internal bool IsMonitorPage => CurrentPage is DeckPage.Monitor or DeckPage.Processes;
    internal bool IsUsagePage => CurrentPage is DeckPage.Usage or DeckPage.Statistics;
    private bool IsProcesses => CurrentPage == DeckPage.Processes;
    private Grid UsageContent => _details ? StatisticsBody : UsageHome;
    private Grid MonitorContent => IsProcesses ? ProcessHome : MonitorHome;
    private void ApplyDefaultPage()
    {
        // Opening on the part under the pointer (DefaultDeckPage.Hover), the part taken by OpenAtPointer chose the page; that
        // choice is spent here. A page hotkey still wins; the clock, a page the settings leave out and an opening without the
        // pointer (a hotkey) keep the last page. The file transfer's count opens its page with the file transfer in front.
        var part = _hoverPart; _hoverPart = null;
        DeckPage? hover = part is { Page: { } chosen } && DeckPages.Shown(Settings, chosen) ? chosen : null;

        var wanted = hover ?? DeckPages.Opening(Settings.DefaultPage) ?? _page;
        if (wanted != _page && DeckPages.Shown(Settings, wanted)) SelectPage(wanted, false);
    }
    // The page switch moves as one: the old page slides away at its original size, while the next
    // page is built at once and comes in from the other side and the panel takes its size (PageHandover).
    internal void SelectPage(DeckPage page, bool remember = true)
    {
        if (!DeckPages.Shown(Settings, page)) return;
        var before = CurrentPage;
        bool changed = before != page;

        if (changed) PageToolTips.CloseWithin(PageContent(before));
        if (changed && _expanded && !_preview)
        {
            // Start before resizing: the shrinking surface can immediately fire MouseLeave.
            _hover.Stop(); _leave.Stop(); _pageSwitchHold.Stop(); _pageSwitchHold.Start();
        }

        if (remember) { Settings.LastPage = page; _app.QueueSave(); }
        bool animate = changed && _expanded && !_preview && Animates && Soft.At(LeavingContent);
        var from = PageContent(before);
        var to = PageContent(page);
        PageHandover.LiveSwitch? live = null;
        if (animate)
        {
            var slot = System.Windows.Controls.Primitives.LayoutInformation.GetLayoutSlot(PageHost);
            live = _handover.BeginLiveSwitch(PageHost, from, to, slot.Width, slot.Height);
        }
        else if (changed)
        {
            _handover.SetActive(to);
        }
        ShowPage(page, animatePage: changed && _expanded && !_preview, keepLeaving: live is not null);
        if (changed) ShowPageContent(CurrentPage);
        if (live is { } leaving)
        {
            bool back = Settings.PageOrder.IndexOf(page) < Settings.PageOrder.IndexOf(before);
            _handover.SendLive(PageHost, leaving, PageContent(page), back ? Handover.Back : Handover.Forward);
            RefreshIslandClip();
        }
        // Chosen again while it shows (the notices hotkey on an open panel): the page starts again from what is unread now.
    }
    private bool _pageFollowPending, _pageFollowQueued;
    // The page chosen on another display's panel (App.PageChosen).
    // A collapsed panel only records the page now and catches up at idle (or immediately when it opens), so wheeling
    // through pages on one display does not synchronously rebuild or detect contexts on every other display.
    internal void FollowPage(DeckPage page)
    {
        if (CurrentPage == page) return;
        if (_expanded || _preview) { SelectPage(page, remember: false); return; }
        _page = page;
        _pageFollowPending = true;
        if (_pageFollowQueued) return;
        _pageFollowQueued = true;
        Dispatcher.BeginInvoke(System.Windows.Threading.DispatcherPriority.ApplicationIdle, FlushFollowPage);
    }
    internal void FlushFollowPage()
    {
        _pageFollowQueued = false;
        if (!_pageFollowPending) return;
        _pageFollowPending = false;
        if (!_expanded && !_preview) ShowPage(CurrentPage, animatePage: false);
    }
    // Builds whichever page deferred its construction while the panel was collapsed.
    internal void OnPageExpanded()
    {
        if (IsUsagePage) OnUsagePageExpanded();
        else if (IsMonitorPage && (_monitorStale || !Settings.ExpandedCustomCards && _monitorView is null || Settings.ExpandedCustomCards && MonitorContent.Children.Count == 0)) RenderMonitor();
    }
    private void ShowPageContent(DeckPage selected)
    {
        var next = PageContent(selected);
        _handover.SetActive(next);
        foreach (var page in DeckPages.Order)
        {
            var previous = PageContent(page);
            if (previous == next || previous.Visibility != Visibility.Visible || PageHost.IsLeaving(previous)) continue;
            previous.Visibility = Visibility.Collapsed;
        }
        if (next.Visibility != Visibility.Visible) next.Visibility = Visibility.Visible;
        if (!next.IsHitTestVisible) next.IsHitTestVisible = true;
        RefreshIslandClip();
    }


    private FrameworkElement PageContent(DeckPage page) => page switch
    {
        DeckPage.Statistics => StatisticsHost,
        DeckPage.Monitor => MonitorHome,
        DeckPage.Processes => ProcessHome,
        _ => UsageHome
    };
    private void ShowPage(DeckPage page, bool animatePage, bool keepLeaving = false)
    {
        // The music page keeps what it built while another page shows (RenderMusic's key), so switching back does not build it again.
        _detailPopup?.Close();
        if (_page != page) { _monitorView?.CloseCard(); _usageHandover = Handover.None; }
        _page = page; _pageFollowPending = false;
        _handover.SetActive(PageContent(page));
        if (!keepLeaving) _handover.Drop();
        if (_fullFrameWidth <= 0 || _screenWork.Width <= 0 || _poweringOff || IsSuppressed || _hiding || _edgeClearing || _expanded && !IsVisible)
        {
            ApplySettings(animatePage, pageOnly: true);
            return;
        }
        _pageWidth = Math.Max(240, Math.Min(DeckPages.Size(Settings, CurrentPage).Width, (_screenWork.Width - 24) / _scale));
        if (_expanded)
        {
            UpdateMotion();
            LayoutExpansion(expanded: true, wasExpanded: true, instant: !animatePage, keyboard: false);
            RenderUsage();
            UpdateMonitorDemand();
            UpdateGrips();
            ReportMoveShape();
        }
        else
        {
            RenderUsage();
        }
    }
    // The wheel walks the shown pages (down moves along the switch, up moves back) or steps the system volume. A wheel that
    // a scrolling part of a page uses (the lyrics, the model details) never arrives, as those mark it handled on the way up;
    // an open menu or the detail popup keeps the wheel to itself as well.
    private void PanelWheel(object sender, MouseWheelEventArgs e)
    {
        if (Settings.MouseWheel == MouseWheelAction.None || !_expanded || _preview || _detailPopup is not null) return;
        var shown = DeckPages.Visible(Settings);
        if (shown.Count < 2) return;
        int at = shown.ToList().IndexOf(CurrentPage);
        if (at < 0) return;
        int next = e.Delta > 0 ? at - 1 : at + 1;
        if (next < 0 || next >= shown.Count) return;
        SelectPage(shown[next]);
        e.Handled = true;
    }
    private void StatisticsPage_Click(object sender, RoutedEventArgs e)
    {
        if (!_details) OpenAllUsage(1, chart: false);
    }
    private void ProcessesPage_Click(object sender, RoutedEventArgs e) => SelectPage(DeckPage.Processes);
    private void MonitorPage_Click(object sender, RoutedEventArgs e) => SelectPage(DeckPage.Monitor);
    private PanelHeader _header = PanelHeader.For(36, 20);
    // The toolbar every page shares: sized from the first visible tab, even on a shorter or taller page.
    private PanelHeader SharedHeader()
    {
        var settings = Settings;
        double wanted = DeckPages.Size(settings, DeckPages.FirstVisible(settings)).Height;
        return PanelHeader.ForPanel(PageHeight(wanted, PanelFor(wanted)));
    }

    private int _headerCornerTheme = -1;
    private void ApplyPageHeader(PanelHeader page)
    {
        var header = page.WithControlsOf(SharedHeader());
        bool gripBoundaryChanged = _header.Height != header.Height;
        _header = header;
        ToolbarRow.Height = new GridLength(header.Row);
        Toolbar.Height = header.Height;
        PageSwitch.Margin = new Thickness(header.Side, 0, 0, 0);
        FitPageButtons(header);
        if (_headerCornerTheme != Look.Generation)
        {
            _headerCornerTheme = Look.Generation;
            var corner = new CornerRadius(Look.Corner(PanelHeader.ButtonRadius));

            foreach (var button in DeckPages.Order.Select(PageButton))
            {
                // A local corner for the navigation buttons only; PanelIconButton keeps its 5 DIP corner elsewhere.
                button.ApplyTemplate();
                if (button.Template?.FindName("Chrome", button) is Border chrome) chrome.CornerRadius = corner;
            }
            PageCapsule.CornerRadius = corner;
        }
        SettingsButton.Height = header.SettingsHeight;
        ToolbarActions.Margin = new Thickness(0, 0, header.RightMargin, 0);
        PlaceClock();
        // Refresh the grip boundary when the shared toolbar changes without resizing the island.
        if (gripBoundaryChanged) UpdateGrips();
    }
    private void RenderPageSwitch()
    {
        PageSwitch.Visibility = Visibility.Visible;
        OrderPageButtons();

        foreach (var page in DeckPages.Order)
            PageButton(page).Foreground = UI.Brush(CurrentPage == page ? Look.Primary : Look.Secondary);
        PlaceClock();
        PlacePageCapsule();
    }
}
