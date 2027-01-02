// BrimDeck Lite | adapted from BrimDeck v1.4.4 for personal use.
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Documents;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Shapes;
using System.Windows.Shell;
using System.Windows.Threading;
using Microsoft.Win32;
using BrimDeck.Core;

namespace BrimDeck;

public sealed partial class SettingsWindow : Window, IKeepsAppFonts
{
    protected override System.Windows.Automation.Peers.AutomationPeer OnCreateAutomationPeer() => new TitledWindowPeer(this);
    private SettingsPalette _palette = new(false);
    private string Surface => _palette.Surface;
    private string Divider => _palette.Divider;
    private string Inset => _palette.Inset;
    private string TextPrimary => _look?.Text ?? _palette.Primary;
    private string TextSecondary => _look?.Dim ?? _palette.Secondary;
    private string TextTertiary => _look?.Faint ?? _palette.Tertiary;
    private readonly App _app;
    private readonly StackPanel _navigation = new();
    private readonly StackPanel _content = new();
    private readonly TextBlock _status = new BrowserLabel() { Visibility = Visibility.Collapsed, TextWrapping = TextWrapping.Wrap };
    private ScrollViewer _scroll = null!;
    internal const int MonitorSettingsPage = 2;
    internal const int UsageSettingsPage = 4;
    internal const int PricingSettingsPage = 5;
    internal const int AiReminderPage = 13;
    internal const int GeneralPage = 6;
    internal const int IslandPage = 0;
    private const int SizePage = 1, InteractionSettingsPage = 3;
    private static int NavPage(int page) => page is SizePage or InteractionSettingsPage ? IslandPage : page;
    private static string PageTitle(int page) => NavPage(page) switch
    {
        IslandPage => "顶部灵动岛", 7 => "外观", 8 => "Dock 栏", 10 => "日历与计时", 12 => "音乐与歌词", _ => _pages[page]
    };
    private static readonly string[] _pages =
        ["灵动岛外观", "面板尺寸", "系统监控", "展开与收起", "AI 用量", "模型价格",
         "常规", "Dock 外观", "底部 Dock", "应用与窗口", "日历与专注", "启动台", "音乐与歌词", "AI 消息提醒"];
    private static readonly int[] PageOrder = [GeneralPage, 7, 8, 12, IslandPage, 9, 11, MonitorSettingsPage, UsageSettingsPage, AiReminderPage, PricingSettingsPage, 10];
    private readonly (Button Button, Path Icon, TextBlock Label)[] _navigationItems = new (Button, Path, TextBlock)[_pages.Length];
    private int _page;
    public FrameworkElement RootVisual { get; private set; } = null!;
    // The whole page, including the part scrolled out of view.
    private DeckSettings S => _app.Settings;
    private event Action? PaletteChanged;

    public SettingsWindow(App app, int page)
    {
        _page = _selectedPage = (uint)page < _pages.Length ? page : GeneralPage;
        SetupDock();
        _app = app;
        foreach (string name in new[] { "SettingsResources", "DockSettingsResources" })
            Resources.MergedDictionaries.Add(new ResourceDictionary { Source = new Uri($"/LumaIsland;component/{name}.xaml", UriKind.Relative) });
        using (OwnFonts()) Fonts.Publish(Resources);
        Style = (Style)FindResource(typeof(Window));
        // The popup follows Dock size rather than overwriting saved legacy window dimensions.
        WindowStartupLocation = WindowStartupLocation.CenterScreen;
        UseLayoutRounding = true;
        SnapsToDevicePixels = true;
        _chrome = new Native.DockSettingsChrome(this);
        SourceInitialized += (_, _) => RefreshBackdrop();
        Loaded += (_, _) => FitDock(true);
        DpiChanged += (_, _) => Dispatcher.BeginInvoke(() => FitDock(false));
        KeyDown += (_, e) =>
        {
            if (e.Key == Key.Escape && !e.Handled)
            {
                if (Searching) _filter.Clear();
                else Close();
                e.Handled = true;
            }
            if (e.Key == Key.F && Keyboard.Modifiers == ModifierKeys.Control)
            {
                _filter.Focus(); _filter.SelectAll(); e.Handled = true;
            }
        };
        SystemEvents.UserPreferenceChanged += SystemThemeChanged;
        ReleaseFocusOnEmptyClick(this, () => RootVisual);
        // Moving focus scrolls the control just into view; a little more keeps its focus outline visible at the edges.
        bool widening = false;
        _content.AddHandler(RequestBringIntoViewEvent, new RequestBringIntoViewEventHandler((_, e) =>
        {
            if (widening || !e.TargetRect.IsEmpty || e.TargetObject is not FrameworkElement target || !_content.IsAncestorOf(target)) return;
            e.Handled = true; widening = true;
            try { target.BringIntoView(new Rect(-6, -6, target.ActualWidth + 12, target.ActualHeight + 12)); }
            finally { widening = false; }
        }));
        if (_app.Updates is { } updates)
        {
            updates.Changed += RefreshUpdates;
            Closed += (_, _) => updates.Changed -= RefreshUpdates;
        }
        SizeChanged += (_, _) =>
        {
            if (_priceTable is not null) _priceTable.Height = PriceTableHeight;
        };
        Activated += (_, _) =>
        {
            // The main settings and the panel can both change these while this window is open.
            if (_page == UsageSettingsPage && _usageState != UsageState()) ShowPage(UsageSettingsPage);
        };
        Closed += (_, _) =>
        {
            SystemEvents.UserPreferenceChanged -= SystemThemeChanged;
            if (_watchingPrices) _app.Prices.Changed -= PricesChanged;
            _refreshUpdates = null;
        };
        RebuildTheme();
    }

    private void SystemThemeChanged(object sender, UserPreferenceChangedEventArgs e)
    {
        if (_look is null && !Dispatcher.HasShutdownStarted) Dispatcher.BeginInvoke(() =>
        { if (IsLoaded && S.Theme == SettingsTheme.System && SettingsPalette.IsDark(S.Theme) != _palette.Dark) RebuildTheme(); });
    }
    // The window keeps the app's own fonts whatever interface font the user chose (Fonts.Plain), unless the user asked for it to follow
    // the chosen one (DeckSettings.SettingsFollowsFont). The font row keeps them either way (AppearanceSection), so a font that is
    // hard to read can be changed back. Fonts.Use leaves this window alone (IKeepsAppFonts); a change of font or of the switch rebuilds it.
    private IDisposable? OwnFonts() => S.SettingsFollowsFont ? null : Fonts.Plain();
    // The family for what this window builds or draws outside a rebuild (a dialog, a popup, a tick label).
    internal FontFamily SettingsFont(UiFontRole role) => _look?.Font is { Length: > 0 } family ? new FontFamily(family) :
        S.SettingsFollowsFont && !Fonts.IsPlain ? Fonts.Of(role) : Fonts.PlainOf(role);
    internal void RebuildTheme() { using (OwnFonts()) { Fonts.Publish(Resources); RebuildThemeCore(); } }
    // Clicking anything that is not a control takes focus off a text field, as elsewhere in Windows (EmptyClickFocus).
    private static void ReleaseFocusOnEmptyClick(Window window, Func<UIElement> holder) => EmptyClickFocus.Attach(window, holder);
    private TextBlock TextLine(string text, double size = 13, string color = "#F1F1F4", FontWeight? weight = null)
    {
        var block = UI.Line(text, size, color, weight); block.FontFamily = SettingsFont(UiFontRole.Panel);
        string? resource = color == TextPrimary ? "SettingsTextPrimary" : color == TextSecondary ? "SettingsTextSecondary" :
            color is "#F0A6AA" or "#B12E3A" ? "SettingsError" : null;
        if (resource is not null) block.SetResourceReference(TextBlock.ForegroundProperty, resource);
        return block;
    }
    public void SaveStatus(string message, bool error = false)
    { _status.Text = error ? message : ""; _status.Foreground = UI.Brush(_palette.Dark ? "#F0A6AA" : "#B12E3A"); _status.Visibility = error ? Visibility.Visible : Visibility.Collapsed; }

    private Button ActionButton(string text, Action action, bool primary = false)
    {
        var button = new Button { Content = text, Style = (Style)FindResource(primary ? "SettingsPrimaryButton" : "SettingsButton") };
        button.Click += (_, _) => action(); return button;
    }

    private Button WindowButton(string glyph, string label, Action action, bool close = false)
    {
        var button = ActionButton("", action); button.Content = CaptionIcon(glyph); button.Width = 42; button.Height = 32;
        button.Padding = new Thickness(0); button.Margin = new Thickness(1, 4, 0, 0); button.ToolTip = label;
        if (close) button.Style = (Style)FindResource("SettingsCloseButton");
        WindowChrome.SetIsHitTestVisibleInChrome(button, true); AutomationProperties.SetName(button, label); return button;
    }
    private Path CaptionIcon(string kind)
    {
        var data = kind switch { "minimize" => "M 1,6 L 11,6", "maximize" => "M 1,1 L 11,1 L 11,11 L 1,11 Z",
            "restore" => "M 4,1 L 11,1 L 11,8 M 1,4 L 8,4 L 8,11 L 1,11 Z", _ => "M 1,1 L 11,11 M 11,1 L 1,11" };
        var path = Stroke(data,12,12,TextSecondary);
        path.SetBinding(Shape.StrokeProperty, new System.Windows.Data.Binding("Foreground") { RelativeSource = new System.Windows.Data.RelativeSource(System.Windows.Data.RelativeSourceMode.FindAncestor, typeof(Button), 1) });
        return path;
    }

    // Small vector icons drawn with strokes, independent of icon font availability.
    private static Path Stroke(string data, double width, double height, string color) => new()
    {
        Data = Geometry.Parse(data), Width = width, Height = height, Stroke = UI.Brush(color), StrokeThickness = 1.4,
        StrokeStartLineCap = PenLineCap.Round, StrokeEndLineCap = PenLineCap.Round, StrokeLineJoin = PenLineJoin.Round,
        Stretch = Stretch.None, VerticalAlignment = VerticalAlignment.Center, HorizontalAlignment = HorizontalAlignment.Center
    };
    private void Change(Action<DeckSettings> edit, DeckRefresh refresh = DeckRefresh.All)
    {
        var settings = S.Copy(); edit(settings); _app.UpdateSettings(settings, refresh);
    }
    // Many choices rebuild the page. The control that had keyboard focus is replaced by an identical one, so focus
    // moves to it by name (and position among controls of the same name) instead of being dropped.
    private (string Key, int Index)? _focusToRestore;
    private static string FocusKey(DependencyObject element) =>
        AutomationProperties.GetAutomationId(element) is { Length: > 0 } id ? "#" + id : AutomationProperties.GetName(element);
    private IEnumerable<FrameworkElement> FocusCandidates(string key) =>
        new DependencyObject[] { _navigation, _content }.SelectMany(Descendants).OfType<FrameworkElement>().Where(e => e.Focusable && FocusKey(e) == key);
    private static IEnumerable<DependencyObject> Descendants(DependencyObject root)
    {
        yield return root;
        foreach (var child in LogicalTreeHelper.GetChildren(root).OfType<DependencyObject>())
            foreach (var item in Descendants(child)) yield return item;
    }
    private void RememberFocus(bool rebuildingNavigation = false)
    {
        if (_focusToRestore is not null || Keyboard.FocusedElement is not FrameworkElement focused) return;
        if (!_content.IsAncestorOf(focused) && !(rebuildingNavigation && _navigation.IsAncestorOf(focused))) return;
        var key = FocusKey(focused);
        if (key.Length == 0) return;
        int index = FocusCandidates(key).ToList().IndexOf(focused);
        if (index >= 0) _focusToRestore = (key, index);
    }
    private void RestoreFocus()
    {
        if (_focusToRestore is not { } target) return;
        _focusToRestore = null;
        Dispatcher.BeginInvoke(() =>
        {
            if (Keyboard.FocusedElement is FrameworkElement current && IsAncestorOf(current)) return;
            FocusCandidates(target.Key).Where(e => e.IsVisible && e.IsEnabled).ElementAtOrDefault(target.Index)?.Focus();
        }, System.Windows.Threading.DispatcherPriority.Loaded);
    }

    private void BuildNavigation()
    {
        foreach (int i in PageOrder)
        {
            var row = new StackPanel { Orientation = Orientation.Horizontal };
            var icon = NavigationIcon(i, TextSecondary);
            icon.Margin = new Thickness(1, 0, 12, 0);
            var label = TextLine(PageTitle(i), 13, TextPrimary, FontWeights.Normal);
            label.VerticalAlignment = VerticalAlignment.Center;
            row.Children.Add(icon);
            row.Children.Add(label);
            var button = new Button { Style = (Style)FindResource("SettingsNav"), Content = row, Margin = new Thickness(0, 1, 0, 1) };
            button.Click += (_, _) => { if (Searching) FocusPage(i); else Navigate(i); };
            AutomationProperties.SetName(button, PageTitle(i));
            AutomationProperties.SetAutomationId(button, "nav_" + i);
            _navigation.Children.Add(button);
            _navigationItems[i] = (button, icon, label);
        }
        SetNavigationSelected(_selectedPage, !Searching);
    }

    private void SetNavigationSelected(int page, bool selected)
    {
        var (button, icon, label) = _navigationItems[NavPage(page)];
        button.Tag = selected ? "Selected" : null;
        icon.Stroke = Ink(selected ? "Accent" : "Dim");
        label.FontWeight = selected ? FontWeights.SemiBold : FontWeights.Normal;
        if (selected) Dispatcher.BeginInvoke(() =>
        {
            if (button.IsLoaded && NavPage(_selectedPage) == NavPage(page)) button.BringIntoView();
        });
    }

    internal void FocusPage(int page)
    {
        if (_filter.Text.Length > 0) _filter.Clear();
        ShowPage(page);
        _scroll.ScrollToTop();
    }

    // Let the selection paint and process queued input before building the next page. Links and
    // programmatic refreshes still use ShowPage directly (some callers immediately reveal a row).
    private int _selectedPage, _navigationVersion;
    private void SelectNavigation(int page)
    {
        if (_selectedPage == page) return;
        SetNavigationSelected(_selectedPage, false);
        _selectedPage = page;
        SetNavigationSelected(page, !Searching);
    }

    private async void Navigate(int page)
    {
        if (!IsLoaded) { ShowPage(page); return; }
        if (page == _selectedPage) return;
        int version = ++_navigationVersion;
        SelectNavigation(page);
        if (page == _page) return;
        await Dispatcher.Yield(DispatcherPriority.Background);
        if (!IsLoaded || version != _navigationVersion) return;
        using (OwnFonts()) ShowPageCore(page);
    }
    public void ShowPage(int page)
    {
        if (page < 0 || page >= _navigationItems.Length) return;
        ++_navigationVersion;
        SelectNavigation(page);

        using (OwnFonts()) ShowPageCore(page);
    }
    public static string StyleName(CompactStyle style) => style switch { CompactStyle.Notch => Loc.T("刘海", "Notch"), CompactStyle.Capsule => Loc.T("胶囊", "Capsule"), _ => Loc.T("指示条", "Indicator") };
    // Same preview, radio template and layout as the original Compact page.
    private void CollapsedStyleCards()
    {
        SectionTitle(Loc.T("收起样式", "Collapsed style"));
        // The grid clips at its own bounds, so each card keeps 3 DIP or more of its cell free on every side of the
        // keyboard focus ring: 6 DIP left and right (the grid overhangs the page by the same amount) and 3 DIP above.
        var styles=new UniformGrid { Columns=3,Margin=new Thickness(-6,0,-6,0) };
        foreach(var style in Enum.GetValues<CompactStyle>())
        {
            var button=new RadioButton { Style=(Style)FindResource("SettingsChoice"),Content=CompactStylePreview.Create(style,_palette.Dark,false),Margin=new Thickness(6,3,6,0),Tag=StyleName(style),GroupName="CompactStyle",IsChecked=S.Style==style };
            button.Checked += (_, _) =>
            {
                if (S.Style == style) return;
                Change(s => { s.Style = style; s.LineOpens = IndicatorOpens.Panel; });
                ShowPage(0);
            };
            AutomationProperties.SetName(button, StyleName(style));
            styles.Children.Add(button);
        }
        _content.Children.Add(styles);
    }
    private FrameworkElement LiteOptions<T>(string title, T current, (T value, string label)[] choices, Action<T> apply, TextBlock? subtitle = null)
    {
        var options = new UniformGrid { Columns = choices.Length, Width = Math.Min(336, choices.Length * (Math.Max(2, choices.Max(v => v.label.Length)) * 13 + 26)) };
        foreach (var (value, label) in choices)
        {
            var option = new RadioButton { Content = label, Style = (Style)FindResource("SettingsSegment"),
                GroupName = title, IsChecked = EqualityComparer<T>.Default.Equals(current, value) };
            AutomationProperties.SetName(option, title + " · " + label);
            option.Checked += (_, _) => apply(value);
            options.Children.Add(option);
        }
        return Row(title, SegmentBorder(options), subtitle);
    }
    // Pair the stock number box with the same slider used for panel dimensions.
    private FrameworkElement Adjustment(string title, double value, double min, double max,
        string unit, Action<double> change, double tick = 1, double[]? steps = null)
    {
        var (slider, number) = NumericControls(title, value, min, max, tick, unit, change, steps);
        var line = new StackPanel { Orientation = Orientation.Horizontal };
        slider.Width = 132;
        slider.Margin = new Thickness(0, 0, 10, 0);
        number.Width = 128;
        line.Children.Add(slider);
        line.Children.Add(number);
        return Row(title, line);
    }

    private void AppearancePage()
    {
        CollapsedStyleCards();
        SectionTitle("面板配色");
        Group(LiteOptions<string>("主题", S.PanelTheme,
            [(PanelThemes.Dark, "深色"), (PanelThemes.Light, "浅色")],
            theme => Change(s =>
            {
                s.PanelTheme = theme;
                s.Theme = theme == PanelThemes.Light ? SettingsTheme.Light : SettingsTheme.Dark;
            })));

        if (_app.UsageEnabled && S.Style != CompactStyle.Line && S.UsagePage && S.QuotaApps.Count > 0)
        {
            SectionTitle("收起时的额度显示");
            Group(Toggle("显示额度圆环", S.ShowsSummary(S.Style), v =>
                {
                    Change(s => s.NotchSummary = s.CapsuleSummary = v);
                    ShowPage(0);
                }),
                Toggle("圆环显示剩余额度", S.QuotaRingRemaining,
                    v => Change(s => s.QuotaRingRemaining = v), enabled: S.ShowsSummary(S.Style)),
                Toggle("显示额度百分比", S.QuotaRingFigures,
                    v => Change(s => s.QuotaRingFigures = v), enabled: S.ShowsSummary(S.Style)));
        }

        SectionTitle("动画");
        var duration = Adjustment("展开动画时长", S.AnimationDuration, 100, 1000, "ms",
            v => Change(s => s.AnimationDuration = (int)v), tick: 20);
        duration.IsEnabled = S.Animations;
        Group(Toggle("使用过渡动画", S.Animations, v =>
        {
            Change(s => s.Animations = v);
            duration.IsEnabled = v;
        }), duration);
    }

    private void DimensionsPage()
    {
        var style = S.Style;
        SectionTitle("收起时 · " + StyleName(style));
        if (style == CompactStyle.Line)
        {
            Group(Adjustment("长度", S.LineLength, CollapsedLimits.LineLengthMin, CollapsedLimits.LineLengthMax,
                    "DIP", v => Change(s => s.LineLength = v)),
                Adjustment("粗细", S.LineThickness, CollapsedLimits.LineThicknessMin, CollapsedLimits.LineThicknessMax,
                    "DIP", v => Change(s => s.LineThickness = v), steps: [2, 2.5, 3, 3.5, 4, 4.5, 5, 5.5, 6, 6.5, 7, 7.5, 8]));
        }
        else
        {
            bool capsule = style == CompactStyle.Capsule;
            double width = capsule ? S.CapsuleWidth : S.NotchWidth;
            var manual = Adjustment("宽度", width,
                capsule ? CollapsedLimits.CapsuleWidthMin : CollapsedLimits.NotchWidthMin,
                Math.Max(DeckPages.MaxWidth, width), "DIP", v => Change(s => s.SetCompactWidth(style, v)));
            manual.IsEnabled = !S.CompactAutoWidth(style);
            Group(Toggle("宽度跟随内容", S.CompactAutoWidth(style), v =>
                {
                    Change(s => s.SetCompactAutoWidth(style, v));
                    manual.IsEnabled = !v;
                }),
                manual,
                Adjustment("高度", capsule ? S.CapsuleHeight : S.NotchHeight,
                    capsule ? CollapsedLimits.CapsuleHeightMin : CollapsedLimits.NotchHeightMin,
                    capsule ? CollapsedLimits.CapsuleHeightMax : CollapsedLimits.NotchHeightMax, "DIP",
                    v => Change(s => { if (capsule) s.CapsuleHeight = v; else s.NotchHeight = v; })));
        }

        SectionTitle("展开时 · 四页共用尺寸");
        var presets = new UniformGrid { Columns = 3, Margin = new Thickness(-4, 4, -4, 0) };
        var widthRow = Dimension("面板宽度", S.Width, S.MinimumWidth, DeckPages.MaxWidth,
            v => Change(s => DeckPages.SetSize(s, DeckPage.Usage, v, s.Height)), out var showWidth);
        var heightRow = Dimension("面板高度", S.Height, DeckPages.MinHeight, DeckPages.MaxHeight,
            v => Change(s => DeckPages.SetSize(s, DeckPage.Usage, s.Width, v)), out var showHeight);
        foreach (var size in Enum.GetValues<PanelSize>())
        {
            var (width, height) = S.PresetSize(size);
            var label = size switch { PanelSize.Compact => "紧凑", PanelSize.Spacious => "宽敞", _ => "标准" };
            var button = ActionButton($"{label}   {width:0} × {height:0}", () =>
            {
                Change(s => DeckPages.SetSize(s, DeckPage.Usage, width, height));
                showWidth(S.Width);
                showHeight(S.Height);
            });
            button.Style = (Style)FindResource("SettingsOutlineButton");
            button.Margin = new Thickness(4, 0, 4, 6);
            presets.Children.Add(button);
        }
        widthRow.Margin = heightRow.Margin = new Thickness(0, 8, 0, 8);
        Group(presets, widthRow, heightRow);
    }

    private void InteractionPage()
    {
        var pages = new List<(DefaultDeckPage, string)> { (DefaultDeckPage.Last, "上次") };
        foreach (var page in DeckPages.Visible(S))
        {
            switch (page)
            {
                case DeckPage.Usage: pages.Add((DefaultDeckPage.Usage, "用量")); break;
                case DeckPage.Statistics: pages.Add((DefaultDeckPage.Statistics, "统计")); break;
                case DeckPage.Monitor: pages.Add((DefaultDeckPage.Monitor, "性能")); break;
                case DeckPage.Processes: pages.Add((DefaultDeckPage.Processes, "进程")); break;
            }
        }
        SectionTitle("打开面板");
        var delay = Adjustment("悬停展开延迟", S.OpenDelay, 0, 2000, "ms",
            v => Change(s => s.OpenDelay = (int)v), tick: 50);
        delay.IsEnabled = !S.ClickToExpand;
        Group(LiteOptions<bool>("展开方式", S.ClickToExpand, [(false, "悬停"), (true, "点击")], click =>
            {
                Change(s => s.ClickToExpand = click);
                delay.IsEnabled = !click;
            }),
            delay,
            Adjustment("移开后收起延迟", S.CloseDelay, 0, 2000, "ms",
                v => Change(s => s.CloseDelay = (int)v), tick: 50));
        SectionTitle("面板操作");
        Group(LiteOptions<DefaultDeckPage>("打开页面", S.DefaultPage, pages.ToArray(), v => Change(s => s.DefaultPage = v)),
            Toggle("滚动鼠标滚轮切换页面", S.MouseWheel == MouseWheelAction.Pages,
                v => Change(s => s.MouseWheel = v ? MouseWheelAction.Pages : MouseWheelAction.None)),
            Toggle("右击展开的面板打开设置", S.RightClickSettings, v => Change(s => s.RightClickSettings = v)));
    }

    private (bool Enabled, bool Automatic, bool Hidden) _usageState;
    private (bool, bool, bool) UsageState() => (_app.UsageEnabled, S.UsageAutoSync, _app.UserHidden);

    private bool ConfirmLiveQuota(AppEntry entry)
    {
        string query = entry.Id == ProviderId.Antigravity
            ? "同步时仅通过官方 CLI 执行 agy usage --json，使用 CLI 当前登录的账号。未安装或未登录时将跳过额度查询。"
            : $"同步时使用 {entry.Name} 现有的登录状态向服务商查询额度。";
        return Confirm($"开启 {entry.Name} 实时额度？", query + "查询可能需要联网。关闭后仍可查看本机历史用量。",
            "开启实时查询", danger: false);
    }

    private void UsagePreferences()
    {
        _usageState = UsageState();
        bool enabled = _usageState.Enabled;
        if (!enabled)
        {
            var general = ActionButton("前往常规", () => ShowPage(GeneralPage));
            general.Style = (Style)FindResource("SettingsOutlineButton");
            SectionTitle("AI 用量与历史统计已关闭", general);
        }
        SectionTitle("历史用量来源");
        Group(S.Apps.Select(entry => Toggle(entry.Name, entry.Enabled, selected =>
        {
            if (_app.UsageEnabled) Change(s =>
            {
                s.SetEnabled(entry.Id, selected);
                if (!selected) s.SetLiveQuota(entry.Id, false);
            });
            ShowPage(UsageSettingsPage);
        }, enabled: enabled)).ToArray());

        bool openCode = S.Entry(ProviderId.OpenCode)?.Enabled == true;
        SectionTitle("顶部额度");
        Group(Toggle("同时显示 OpenCode 额度", S.ShowOpenCodeQuota, selected =>
        {
            if (_app.UsageEnabled) Change(s =>
            {
                s.ShowOpenCodeQuota = selected;
                if (!selected) s.SetLiveQuota(ProviderId.OpenCode, false);
            });
            ShowPage(UsageSettingsPage);
        }, enabled: enabled && openCode, help: "默认显示 Codex 和 Antigravity。要添加 OpenCode，请先开启它的历史用量。"));

        SectionTitle("实时查询账号额度");
        Group(S.Apps.Select(entry => Toggle($"{entry.Name} 实时额度", entry.LiveQuota, live =>
        {
            if ((live && !ConfirmLiveQuota(entry)) || !_app.UsageEnabled ||
                (live && (S.Entry(entry.Id)?.Enabled != true || !S.ShowsQuota(entry.Id))))
            {
                ShowPage(UsageSettingsPage);
                return;
            }
            Change(s => s.SetLiveQuota(entry.Id, live));
        }, enabled: enabled && entry.Enabled && S.ShowsQuota(entry.Id),
            help: entry.Id == ProviderId.Antigravity ? "需要安装并登录支持 agy usage --json 的官方 CLI。" : null)).ToArray());
        var privacy = TextLine("实时查询默认关闭。关闭某项后，仍可查看该应用的本机历史记录。", 12, TextSecondary);
        privacy.TextWrapping = TextWrapping.Wrap;
        privacy.Margin = new Thickness(4, 3, 4, 6);
        _content.Children.Add(privacy);

        var sync = ActionButton("立即同步", () =>
        {
            if (_app.UsageEnabled && S.EnabledApps.Count > 0) _app.Deck.SyncNow();
        });
        sync.Style = (Style)FindResource("SettingsOutlineButton");
        sync.IsEnabled = enabled && !_app.UserHidden && S.EnabledApps.Count > 0;
        SectionTitle("同步", sync);
        if (_app.UserHidden)
        {
            var tip = TextLine("顶部面板当前已隐藏，同步暂停。切换到「上岛下栏」和「悬浮横线」即可同步。", 12, TextSecondary);
            tip.TextWrapping = TextWrapping.Wrap;
            tip.Margin = new Thickness(0, 0, 0, 12);
            _content.Children.Add(tip);
        }
        Group(Toggle("自动同步用量", S.UsageAutoSync, v =>
        {
            if (_app.UsageEnabled) Change(s => s.UsageAutoSync = v);
            _usageState = UsageState();
        }, enabled: enabled));
    }

    private void ShowPageCore(int page)
    {
        RememberFocus();
        double keep = page == _page ? Math.Max(_scroll.VerticalOffset, _keptOffset) : 0; _keptOffset = 0;
        if (page != AiReminderPage) _aiReport = null;
        _page = page;

        _content.Children.Clear();
        _refreshUpdates = null;
        ClearPricingControls();
        _scroll.ScrollToTop();
        _heading.Text = Searching ? "查找设置" : PageTitle(page);
        AutomationProperties.SetName(this, "LumaDeck 设置 · " + _heading.Text);
        if (Searching)
        {
            SearchResults();
            return;
        }
        if (NavPage(page) == IslandPage) IslandTabs(page);
        switch (page)
        {
            case AiReminderPage: AiSettings(); break;
            case >= GeneralPage: DockPage(page); break;
            case IslandPage: AppearancePage(); break;
            case 1: DimensionsPage(); break;
            case MonitorSettingsPage:
                if (S.Style != CompactStyle.Line)
                {
                    SectionTitle("收起显示");
                    Group(Toggle("显示 CPU 和内存占用", S.ShowsMonitor(S.Style), v => Change(s => s.NotchMonitor = s.CapsuleMonitor = v)));
                }
                SectionTitle("进程排行");
                Group(LiteOptions<int>("最多显示", S.ProcessLimit,
                    [(5, "5 个"), (8, "8 个"), (12, "12 个"), (0, "自动")],
                    v => Change(s => s.ChooseProcessLimit(v))));
                SectionTitle("性能读数");
                Group(Toggle("实时上传和下载速度", S.ShowsExpanded(ExpandedItem.Download) || S.ShowsExpanded(ExpandedItem.Upload),
                        v => Change(s => s.ShowReadings(v, ExpandedItem.Download, ExpandedItem.Upload))),
                    Toggle("磁盘占用", S.MonitorStorage, v => Change(s => s.ShowReadings(v, ExpandedItem.Storage))),
                    Toggle("显示可用空间", S.MonitorShowFree, v => Change(s => s.MonitorShowFree = v)),
                    Toggle("CPU 和 GPU 温度", S.MonitorTemperatures, v => Change(s => s.MonitorTemperatures = v),
                        help: "默认关闭。只显示硬件和驱动能提供的温度，读取异常时请关闭。"));
                break;
            case 3: InteractionPage(); break;
            case UsageSettingsPage: UsagePreferences(); break;
            case PricingSettingsPage: ModelPrices(); break;
        }
        if (_content.Children.Count > 0 && _content.Children[^1] is Border lastGroup) lastGroup.Margin = new Thickness(lastGroup.Margin.Left, lastGroup.Margin.Top, lastGroup.Margin.Right, 0);
        // Apply the offset before the frame is drawn, so the rebuilt page never shows its top for a frame.
        if (keep > 0) { _scroll.UpdateLayout(); _scroll.ScrollToVerticalOffset(keep); _scroll.UpdateLayout(); }
        RestoreFocus();
    }
    // The scroll position of the page being rebuilt by a theme change, whose scroll viewer is replaced.
    private double _keptOffset;
    private static Path NavigationIcon(int page, string color) => Stroke(page switch
    {
        GeneralPage => "M7,1 H9 L9.5,3 11,3.8 13,3 14.4,5.2 13,6.8 V9.2 L14.4,10.8 13,13 11,12.2 9.5,13 9,15 H7 L6.5,13 5,12.2 3,13 1.6,10.8 3,9.2 V6.8 L1.6,5.2 3,3 5,3.8 6.5,3 Z M8,5.6 A2.4,2.4 0 1 0 8.01,5.6",
        7 => "M5,9 L12,1.8 A1.55,1.55 0 0 1 14.2,4 L7,11 Z M5,9 C1,9 4,12 1,14 C6,15 7,13 7,11",
        8 => "M 2,5 H 14 A 1,1 0 0 1 15,6 V 10 A 1,1 0 0 1 14,11 H 2 A 1,1 0 0 1 1,10 V 6 A 1,1 0 0 1 2,5 Z M 5,8 V 8.5 M 8,8 V 8.5 M 11,8 V 8.5",
        9 => "M 1,2 H 11 V 10 H 1 Z M 5,10 V 14 H 15 V 6 H 11",
        10 => "M 2,3 H 14 V 14 H 2 Z M 2,6 H 14 M 5,1 V 4 M 11,1 V 4 M 6,10 H 10",
        11 => "M 2,2 H 6 V 6 H 2 Z M 10,2 H 14 V 6 H 10 Z M 2,10 H 6 V 14 H 2 Z M 10,10 H 14 V 14 H 10 Z",
        12 => "M 6,12 V 3 L 13,2 V 11 M 6,12 A 2,2 0 1 1 2,12 A 2,2 0 1 1 6,12 M 13,11 A 2,2 0 1 1 9,11 A 2,2 0 1 1 13,11",
        0 => "M 5,4 H 11 A 4,4 0 0 1 11,12 H 5 A 4,4 0 0 1 5,4 Z M 5,8 H 6",
        1 => "M 1,6 V 1 H 6 M 10,1 H 15 V 6 M 15,10 V 15 H 10 M 6,15 H 1 V 10 M 5,8 H 11",
        2 => "M 1,9 H 4 L 6,4 L 9,13 L 11,7 L 12,9 H 15",
        3 => "M 3,6 L 8,1 L 13,6 M 3,10 L 8,15 L 13,10",
        UsageSettingsPage => "M 2,14 H 14 M 3,11 V 7 M 8,11 V 2 M 13,11 V 5",
        AiReminderPage => "M 2,11 Q 3.5,10 3.5,7 V 6 A 4.5,4.5 0 0 1 12.5,6 V 7 Q 12.5,10 14,11 V 12 H 2 Z M 6,14 Q 8,16 10,14",
        PricingSettingsPage => "M 1,2 H 15 V 14 H 1 Z M 1,6 H 15 M 1,10 H 15 M 6,2 V 14",
        _ => "M 8,1 A 7,7 0 1 1 7.99,1 M 8,7 V 12 M 8,4 V 4.2"
    },16,16,color);
    // Sections and groups are added to the page, or to the panel being collected while one is.
    private Panel? _target;
    private Panel Target => _target ?? _content;
    private StackPanel Collect(Action build)
    {
        var panel = new StackPanel();
        CollectInto(panel, build);
        return panel;
    }
    private void CollectInto(Panel panel, Action build)
    {
        var previous = _target; _target = panel;
        try { build(); } finally { _target = previous; }
    }

    // A group's title: one line of fixed height, 6 above the group's divider. The words, the info icon and the button beside the
    // title are centred in it; the icon and the button are taller than the line and reach over it (each sits in a holder with
    // negative margins), so a title with a borderless button stands as far from its group as one with words only. A button drawn
    // with a border reaches down to 1 DIP from the divider, where it looks pressed against it: such a title stands 13 above the
    // divider, leaving 8 under the button.
    private const double SectionTitleHeight = 26, SectionTitleOverhang = 12;
    private void SectionTitle(string title, FrameworkElement? action = null, Func<string>? help = null)
    {
        var row = new Grid { Height = SectionTitleHeight, Margin = new Thickness(4, 4, 4, action is not null && Boxed(action) ? 6 : 0) };
        row.ColumnDefinitions.Add(new ColumnDefinition()); row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        static Border Overhanging(FrameworkElement child, HorizontalAlignment side) => new()
        {
            Child = child, HorizontalAlignment = side, VerticalAlignment = VerticalAlignment.Center,
            Margin = new Thickness(0, -SectionTitleOverhang, 0, -SectionTitleOverhang)
        };
        var label = TextLine(title, 12.5, TextSecondary, FontWeights.SemiBold); label.VerticalAlignment = VerticalAlignment.Center;
        // An info icon right after the title, as the settings rows carry theirs.
        FrameworkElement heading = help is null ? label : new HelpHeading(label, HelpIcon(title, help, 13)) { HorizontalAlignment = HorizontalAlignment.Left };
        row.Children.Add(Overhanging(heading, HorizontalAlignment.Left));
        if (action is not null)
        {
            action.VerticalAlignment = VerticalAlignment.Center;
            var holder = Overhanging(action, HorizontalAlignment.Right);
            Grid.SetColumn(holder, 1); row.Children.Add(holder);
        }
        Target.Children.Add(row);
    }

    // Whether a title's action shows a border: an outlined button, a bordered box, or a row holding one.
    private bool Boxed(FrameworkElement action)
    {
        var outline = (Style)FindResource("SettingsOutlineButton");
        bool Outlined(Style? style) => style is not null && (style == outline || Outlined(style.BasedOn));
        return action switch
        {
            Button button => Outlined(button.Style),
            Border border => border.BorderThickness != default || border.Child is FrameworkElement child && Boxed(child),
            Panel panel => panel.Children.OfType<FrameworkElement>().Any(Boxed),
            _ => false
        };
    }

    private void Group(params FrameworkElement[] rows) => GroupInto(Target, rows);

    // Optional cards follow the visibility of their content.
    private void GroupShown(params FrameworkElement[] rows) => GroupInto(Target, rows, followVisibility: true);
    private void GroupInto(Panel host, FrameworkElement[] rows, bool followVisibility = false)
    {
        foreach (var row in rows)
        {
            var card = new Border
            {
                Background = Ink("Card"), Child = row, MinHeight = 44, CornerRadius = new CornerRadius(14),
                Padding = new Thickness(16, 4, 16, 4), Margin = new Thickness(0, 3, 0, 3)
            };
            if (followVisibility)
                card.SetBinding(VisibilityProperty, new System.Windows.Data.Binding(nameof(Visibility)) { Source = row });
            host.Children.Add(card);
        }
    }

    // One line per setting: the label at the left, the control at the right, an optional description underneath the label.
    private Grid Row(string title, FrameworkElement control, TextBlock? subtitle = null, Func<string>? help = null)
    {
        var row = new Grid { MinHeight = 36 };
        row.ColumnDefinitions.Add(new ColumnDefinition()); row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var labels = new StackPanel { VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, subtitle is null ? 0 : 5, 12, subtitle is null ? 0 : 5) };
        labels.Children.Add(SettingLabel(title, help));
        if (subtitle is not null) labels.Children.Add(subtitle);
        row.Children.Add(labels);
        control.VerticalAlignment = VerticalAlignment.Center; Grid.SetColumn(control, 1); row.Children.Add(control);
        return row;
    }

    // keepPreview marks the switch alone as a preview control, so a press on the rest of the row still ends the preview.
    private FrameworkElement Toggle(string title, bool value, Action<bool> changed, bool enabled = true, string? help = null, bool keepPreview = false)
    {
        var labels = new StackPanel { Margin = new Thickness(0, 4, 0, 4) };
        labels.Children.Add(TextLine(title, 13.5, TextPrimary, FontWeights.Normal));
        if (!string.IsNullOrWhiteSpace(help))
        {
            var hint = TextLine(help, 12, TextTertiary);
            hint.TextWrapping = TextWrapping.Wrap;
            labels.Children.Add(hint);
        }
        var toggle = new CheckBox
        {
            Content = labels, Style = (Style)FindResource("SettingsToggle"), IsChecked = value,
            MinHeight = help is null ? 36 : 48, IsEnabled = enabled
        };
        AutomationProperties.SetName(toggle, title);
        if (help is not null) AutomationProperties.SetHelpText(toggle, help);
        toggle.Checked += (_, _) => changed(true);
        toggle.Unchecked += (_, _) => changed(false);
        return toggle;
    }

}
