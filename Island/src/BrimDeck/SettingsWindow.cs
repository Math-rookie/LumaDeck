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
    private string Sidebar => _palette.Sidebar;
    private string Divider => _palette.Divider;
    private string Inset => _palette.Inset;
    private string TextPrimary => _palette.Primary;
    private string TextSecondary => _palette.Secondary;
    private string TextTertiary => _palette.Tertiary;
    private readonly App _app;
    private readonly StackPanel _navigation = new();
    private readonly StackPanel _content = new();
    private readonly TextBlock _status = new BrowserLabel() { Visibility = Visibility.Collapsed, TextWrapping = TextWrapping.Wrap };
    private ScrollViewer _scroll = null!;
    internal const int MonitorSettingsPage = 2;
    internal const int UsageSettingsPage = 4;
    internal const int PricingSettingsPage = 5;
    private static readonly string[] _pages = ["灵动岛外观", "面板尺寸", "系统监控", "展开与收起", "AI 用量", "模型价格"];
    private static readonly int[] PageOrder = [0, 1, MonitorSettingsPage, 3, UsageSettingsPage, PricingSettingsPage];
    private readonly (Button Button, Path Icon, TextBlock Label)[] _navigationItems = new (Button, Path, TextBlock)[PageOrder.Length];
    private int _page;
    public FrameworkElement RootVisual { get; private set; } = null!;
    // The whole page, including the part scrolled out of view.
    private DeckSettings S => _app.Settings;
    private event Action? PaletteChanged;

    private const double DefaultWidth = 960, DefaultHeight = 780;
    // The minimum size is 840 x 640, reduced where the screen's work area (less a 24 margin) is smaller. Returns the
    // largest size that fits.
    private (double Width, double Height) FitMinimumSize(Rect work, double scale)
    {
        double fitWidth = work.Width / scale - 24, fitHeight = work.Height / scale - 24;
        MinWidth = Math.Min(840, fitWidth); MinHeight = Math.Min(640, fitHeight);
        return (fitWidth, fitHeight);
    }
    // Keeps the size to open with next time: the normal size, also when the window is maximized or minimized.
    internal void RememberSize()
    {
        var size = WindowState == WindowState.Normal ? new Size(ActualWidth, ActualHeight) : RestoreBounds.Size;
        if (size.IsEmpty || size.Width <= 0 || size.Height <= 0) return;
        bool maximized = WindowState == WindowState.Maximized;
        if (S.SettingsWindowWidth == size.Width && S.SettingsWindowHeight == size.Height && S.SettingsWindowMaximized == maximized) return;
        Change(s => { s.SettingsWindowWidth = size.Width; s.SettingsWindowHeight = size.Height; s.SettingsWindowMaximized = maximized; }, DeckRefresh.None);
    }
    public SettingsWindow(App app)
    {
        _app = app;
        Resources.MergedDictionaries.Add(new ResourceDictionary { Source = new Uri($"/{typeof(SettingsWindow).Assembly.GetName().Name};component/SettingsResources.xaml", UriKind.Relative) });
        using (OwnFonts()) Fonts.Publish(Resources);
        Style =(Style)FindResource(typeof(Window));
        // Sizes are DIPs, so the window looks the same at any scale factor. The default fits the page layout (the content
        // column is at most 858 wide); the last closed size replaces it. Either is fitted to the work area of the screen
        // the window opens on, which CenterScreen takes as the one under the mouse pointer.
        var (_, work, scale) = Native.WindowsHost.CursorScreen();
        var (fitWidth, fitHeight) = FitMinimumSize(work, scale);
        Width = Math.Clamp(S.SettingsWindowWidth ?? DefaultWidth, MinWidth, fitWidth);
        Height = Math.Clamp(S.SettingsWindowHeight ?? DefaultHeight, MinHeight, fitHeight);
        // Dragged to a smaller screen, such as a portrait one, the window must still be able to shrink to fit it.
        IntPtr monitor = IntPtr.Zero;
        void ScreenMaybeChanged()
        {
            if (PresentationSource.FromVisual(this) is null) return;
            var screen = Native.WindowsHost.WindowScreen(this);
            if (screen.Monitor == monitor) return;
            monitor = screen.Monitor; FitMinimumSize(screen.Work, screen.Scale);
        }
        SourceInitialized += (_, _) => ScreenMaybeChanged();
        LocationChanged += (_, _) => ScreenMaybeChanged();
        // WPF also raises DpiChanged with equal old and new values after a move; only a real change needs the sizes again.
        DpiChanged += (_, e) => { if (e.OldDpi.DpiScaleX == e.NewDpi.DpiScaleX) return; monitor = IntPtr.Zero; ScreenMaybeChanged(); };
        WindowStartupLocation = WindowStartupLocation.CenterScreen;
        if (S.SettingsWindowMaximized) WindowState = WindowState.Maximized;
        Closing += (_, _) => { if (!_app.Exiting) RememberSize(); };
        // Text keeps WPF's default layout (Ideal), as the panel's does. Laid out on whole pixels (Display), the strokes of one
        // character came out uneven and the gaps between characters unequal at 150% and above (issue #249).
        UseLayoutRounding = true; SnapsToDevicePixels = true;
        Native.SettingsChrome.Apply(this);
        SourceInitialized += (_, _) => Native.SettingsChrome.SetTheme(this, _palette.Dark);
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
        _app.Prices.Changed += PricesChanged;
        SizeChanged += (_, _) =>
        {
            if (_priceTable is not null) _priceTable.Height = Math.Max(220, ActualHeight - PriceTableReserve);
        };
        Activated += (_, _) =>
        {
            // The main settings and the panel can both change these while this window is open.
            if (_page == UsageSettingsPage && _usageState != UsageState()) ShowPage(UsageSettingsPage);
        };
        Closed += (_, _) =>
        {
            SystemEvents.UserPreferenceChanged -= SystemThemeChanged;
            _app.Prices.Changed -= PricesChanged;
        };
        StateChanged += (_,_) => UpdateCaption();
        RebuildTheme();
    }

    private Button? _maximize;
    private void UpdateCaption()
    {
        // A maximized window has no outline, as in Windows' own windows; it would draw a line along the screen's edges.
        if (RootVisual is Border frame) frame.BorderThickness = new Thickness(WindowState == WindowState.Maximized ? 0 : 1);
        if (_maximize is null) return;
        _maximize.Content = CaptionIcon(WindowState == WindowState.Maximized ? "restore" : "maximize");
        _maximize.ToolTip = WindowState == WindowState.Maximized ? Loc.T("还原", "Restore") : Loc.T("最大化", "Maximize");
        AutomationProperties.SetName(_maximize, (string)_maximize.ToolTip);
    }
    private void SystemThemeChanged(object sender, UserPreferenceChangedEventArgs e)
    {
        if (!Dispatcher.HasShutdownStarted) Dispatcher.BeginInvoke(() =>
        { if (IsLoaded && S.Theme == SettingsTheme.System && SettingsPalette.IsDark(S.Theme) != _palette.Dark) RebuildTheme(); });
    }
    // The window keeps the app's own fonts whatever interface font the user chose (Fonts.Plain), unless the user asked for it to follow
    // the chosen one (DeckSettings.SettingsFollowsFont). The font row keeps them either way (AppearanceSection), so a font that is
    // hard to read can be changed back. Fonts.Use leaves this window alone (IKeepsAppFonts); a change of font or of the switch rebuilds it.
    private IDisposable? OwnFonts() => S.SettingsFollowsFont ? null : Fonts.Plain();
    // The family for what this window builds or draws outside a rebuild (a dialog, a popup, a tick label).
    internal FontFamily SettingsFont(UiFontRole role) => S.SettingsFollowsFont && !Fonts.IsPlain ? Fonts.Of(role) : Fonts.PlainOf(role);
    internal void RebuildTheme() { using (OwnFonts()) { Fonts.Publish(Resources); RebuildThemeCore(); } }
    private void RebuildThemeCore()
    {
        RememberFocus(rebuildingNavigation: true);
        _keptOffset = _scroll?.VerticalOffset ?? 0;
        // A language change rebuilds the window the same way.
        Title = "LumaDeck · 灵动岛设置";
        _palette = new(SettingsPalette.IsDark(S.Theme)); _palette.Apply(Resources);
        Background = UI.Brush(Surface); Foreground = UI.Brush(TextPrimary); FontFamily = SettingsFont(UiFontRole.Panel);
        // Detach reused panels before rebuilding the window's theme-specific surfaces.
        _navigation.Children.Clear(); _content.Children.Clear();
        if (_navigation.Parent is ScrollViewer oldNavigation) oldNavigation.Content = null;
        if (_scroll is not null) _scroll.Content = null;
        if (_status.Parent is Panel oldStatus) oldStatus.Children.Remove(_status);
        var outer = new Grid { Background = UI.Brush(Surface) };
        outer.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(190) }); outer.ColumnDefinitions.Add(new ColumnDefinition());
        var sidebar = new Grid { Background = UI.Brush(Sidebar) };
        sidebar.RowDefinitions.Add(new RowDefinition { Height = new GridLength(100) }); sidebar.RowDefinitions.Add(new RowDefinition());
        sidebar.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        sidebar.Children.Add(Brand(22, new Thickness(24, 0, 22, 0)));
        // The list of pages scrolls once it is taller than the window, so the last pages stay reachable in a short window.
        // Like the page, it always keeps the scroll bar's 16 DIP column, here in place of its right margin, so the buttons and the
        // selected one's background keep their width when the bar appears. The scroll area clips at its edges, so the list keeps a
        // 4 DIP inset at the top, left and right for the keyboard focus outline, which reaches 2 DIP past a button; the scroll
        // area's own margin gives the top and left back, and the buttons stay where they were.
        BuildNavigation();
        _navigation.Margin = new Thickness(8, 4, 4, 12);
        var navigationScroll = new ScrollViewer { Style = (Style)FindResource("SettingsPageScrollViewer"), Content = _navigation, Focusable = false,
            VerticalScrollBarVisibility = ScrollBarVisibility.Auto, HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled, Margin = new Thickness(4, -4, 0, 0) };
        Grid.SetRow(navigationScroll, 1); sidebar.Children.Add(navigationScroll);
        var mainSettings = ActionButton("LumaDeck 设置", _app.OpenLumaSettings);
        mainSettings.Style = (Style)FindResource("SettingsOutlineButton");
        mainSettings.Margin = new Thickness(18, 12, 18, 20);
        mainSettings.ToolTip = "调整桌面布局和底栏";
        Grid.SetRow(mainSettings, 2); sidebar.Children.Add(mainSettings);
        outer.Children.Add(sidebar); outer.Children.Add(new Border { Width = 1, Background = UI.Brush(Divider), HorizontalAlignment = HorizontalAlignment.Right });
        // The scroll area clips at its edges, so the content keeps a 4 DIP inset inside it for keyboard focus outlines
        // that extend past a control; the outer margins give those 4 DIP back and the page stays where it was.
        var main = new DockPanel { Margin = new Thickness(32, 56, 32, 22), MaxWidth = 858 }; Grid.SetColumn(main, 1); outer.Children.Add(main);
        _status.Margin = new Thickness(4, 4, 4, 14); _status.FontSize = 12; DockPanel.SetDock(_status, Dock.Top); main.Children.Add(_status);
        _content.Margin = new Thickness(4);
        // Only the controls inside take focus; a focusable scroll area would draw the system outline around the whole page.
        // The page's scroll bar always keeps its 16 DIP column, taken from the right margin, so no page changes width when it starts scrolling.
        _scroll = new ScrollViewer { Style = (Style)FindResource("SettingsPageScrollViewer"), Content = _content, VerticalScrollBarVisibility = ScrollBarVisibility.Auto, HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled, Padding = new Thickness(0,0,4,0), Margin = new Thickness(0,0,-16,0), Focusable = false }; main.Children.Add(_scroll);
        var caption = new DockPanel { Height = 40, VerticalAlignment = VerticalAlignment.Top, Margin = new Thickness(18, 0, 6, 0), LastChildFill = false }; Grid.SetColumn(caption, 1); outer.Children.Add(caption);
        var buttons = new StackPanel { Orientation = Orientation.Horizontal }; DockPanel.SetDock(buttons, Dock.Right); caption.Children.Add(buttons);
        buttons.Children.Add(WindowButton("minimize", Loc.T("最小化", "Minimize"), () => SystemCommands.MinimizeWindow(this)));
        _maximize = WindowButton("maximize", Loc.T("最大化", "Maximize"), () => { if (WindowState == WindowState.Maximized) SystemCommands.RestoreWindow(this); else SystemCommands.MaximizeWindow(this); }); buttons.Children.Add(_maximize);
        buttons.Children.Add(WindowButton("close", Loc.T("关闭设置", "Close settings"), Close, true));
        // Focusable only to hold focus after a click on empty space; Tab never stops on it and it draws no outline.
        var frame = new Border { Child = outer, BorderBrush = UI.Brush(_palette.Border), BorderThickness = new Thickness(1), Focusable = true, FocusVisualStyle = null };
        KeyboardNavigation.SetIsTabStop(frame, false);
        RadioGroups.Use(); RadioGroups.SetEnabled(frame, true);
        Content = frame; RootVisual = frame; UpdateCaption(); Native.SettingsChrome.SetTheme(this, _palette.Dark); ShowPage(_page);
        _status.SetResourceReference(TextBlock.ForegroundProperty, "SettingsError"); PaletteChanged?.Invoke();
    }
    // Clicking anything that is not a control takes focus off a text field, as elsewhere in Windows (EmptyClickFocus).
    private static void ReleaseFocusOnEmptyClick(Window window, Func<UIElement> holder) => EmptyClickFocus.Attach(window, holder);
    private StackPanel Brand(double size, Thickness margin)
    {
        var brand = new StackPanel { Margin = margin, VerticalAlignment = VerticalAlignment.Center };
        // The wordmark carries the application icon's status dot at its top right: 7 px at the 24 px size, centred on the cap line,
        // 4 px clear of the final letter. The brim line underneath stays.
        var name = Wordmark(size);
        double dot = Math.Round(size * .3), gap = Math.Round(size * .17);
        name.Margin = new Thickness(0, 0, dot + gap, 0); name.TextWrapping = TextWrapping.NoWrap;
        var mark = new Grid { HorizontalAlignment = HorizontalAlignment.Left };
        mark.Children.Add(name);
        mark.Children.Add(new Ellipse { Width = dot, Height = dot, Fill = UI.Brush(_palette.Dark ? "#7AE2C8" : "#188573"), HorizontalAlignment = HorizontalAlignment.Right,
            VerticalAlignment = VerticalAlignment.Top, Margin = new Thickness(0, Math.Round(size * .12), 0, 0), IsHitTestVisible = false });
        brand.Children.Add(mark);
        brand.Children.Add(new Border { Width = 30, Height = 1, Margin = new Thickness(1,7,0,0), HorizontalAlignment = HorizontalAlignment.Left,
            Background = new LinearGradientBrush((Color)ColorConverter.ConvertFromString(TextTertiary), Colors.Transparent, 0) });
        return brand;
    }
    // The product name on one line: a heavier "Luma" followed by a light "Deck".
    private TextBlock Wordmark(double size)
    {
        var name = new BrowserLabel { FontFamily = SettingsFont(UiFontRole.Text), FontSize = size, Foreground = UI.Brush(TextPrimary) };
        name.Inlines.Add(new Run("Luma") { FontWeight = FontWeights.SemiBold });
        name.Inlines.Add(new Run("Deck") { FontWeight = FontWeights.Light, Foreground = UI.Brush(_palette.Dark ? "#C5C5CB" : "#565661") });

        AutomationProperties.SetName(name, "LumaDeck"); return name;
    }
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
        var pages = _pages;
        foreach (int i in PageOrder)
        {

            if (i is 0 or MonitorSettingsPage or UsageSettingsPage)
            {
                var group = TextLine(i switch { 0 => "灵动岛", MonitorSettingsPage => "内容与交互", _ => "用量与费用" }, 11.5, TextTertiary, FontWeights.Medium);
                group.Margin = new Thickness(12, i == 0 ? 0 : 24, 0, 8); _navigation.Children.Add(group);
            }
            var row = new StackPanel { Orientation = Orientation.Horizontal };
            var icon = NavigationIcon(i, TextSecondary);
            var label = TextLine(pages[i], 12.5, TextSecondary, FontWeights.Normal);
            row.Children.Add(new MarkedLine(icon, label, 10));
            var button = new Button { Style = (Style)FindResource("SettingsNav"), Content = row, Margin = new Thickness(0, 0, 0, 4) };
            button.Click += (_, _) => Navigate(i);
            AutomationProperties.SetName(button, pages[i]);
            _navigation.Children.Add(button);
            _navigationItems[i] = (button, icon, label);
        }
        SetNavigationSelected(_selectedPage, true);
    }

    private void SetNavigationSelected(int page, bool selected)
    {
        var (button, icon, label) = _navigationItems[page];
        button.Tag = selected ? "Selected" : null;
        icon.Stroke = UI.Brush(selected ? TextPrimary : TextSecondary);
        label.SetResourceReference(TextBlock.ForegroundProperty, selected ? "SettingsTextPrimary" : "SettingsTextSecondary");
        label.FontWeight = selected ? FontWeights.Medium : FontWeights.Normal;
        // A page opened from the monitor panel may be outside the visible part of the list.
        if (selected) Dispatcher.BeginInvoke(System.Windows.Threading.DispatcherPriority.Loaded, () =>
        {
            if (button.IsLoaded && _selectedPage == page) button.BringIntoView();
        });
    }

    // Let the selection paint and process queued input before building the next page. Links and
    // programmatic refreshes still use ShowPage directly (some callers immediately reveal a row).
    private int _selectedPage, _navigationVersion;
    private void SelectNavigation(int page)
    {
        if (_selectedPage == page) return;
        SetNavigationSelected(_selectedPage, false);
        _selectedPage = page;
        SetNavigationSelected(page, true);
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
        var styles=new UniformGrid { Columns=3,Margin=new Thickness(-6,0,-6,24) };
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
    private FrameworkElement LiteOptions<T>(string title, T current, (T value, string label)[] choices, Action<T> apply)
    {
        var options = new UniformGrid { Columns = choices.Length, Width = choices.Length > 4 ? 310 : 264 };
        foreach (var (value, label) in choices)
        {
            var option = new RadioButton { Content = label, Style = (Style)FindResource("SettingsSegment"),
                GroupName = title, IsChecked = EqualityComparer<T>.Default.Equals(current, value) };
            AutomationProperties.SetName(option, title + " · " + label);
            option.Checked += (_, _) => apply(value);
            options.Children.Add(option);
        }
        return Row(title, SegmentBorder(options));
    }
    // Pair the stock number box with the same slider used for panel dimensions.
    private FrameworkElement Adjustment(string title, double value, double min, double max,
        string unit, Action<double> change, double tick = 1, double[]? steps = null)
    {
        var (slider, number) = NumericControls(title, value, min, max, tick, unit, change, steps);
        var line = new DockPanel { Width = 310 };
        DockPanel.SetDock(number, Dock.Right);
        slider.Margin = new Thickness(0, 0, 12, 0);
        line.Children.Add(number);
        line.Children.Add(slider);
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

        if (_app.UsageEnabled && S.Style != CompactStyle.Line && S.UsagePage && S.EnabledApps.Count > 0)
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
        var placement = TextLine("顶部间距可在「LumaDeck 设置」中调整。", 12, TextSecondary);
        placement.Margin = new Thickness(0, -8, 0, 20);
        _content.Children.Add(placement);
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
        var presets = new UniformGrid { Columns = 3, Margin = new Thickness(-4, 12, -4, 6) };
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
        widthRow.Margin = heightRow.Margin = new Thickness(0, 12, 0, 12);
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
            Toggle("右击展开的面板打开灵动岛设置", S.RightClickSettings, v => Change(s => s.RightClickSettings = v)));
    }

    private (bool Enabled, bool Automatic, bool Live) _usageState;
    private (bool, bool, bool) UsageState() => (_app.UsageEnabled, S.UsageAutoSync, S.LiveAccountQuota);

    private void UsagePreferences()
    {
        _usageState = UsageState();
        bool enabled = _usageState.Enabled;
        var state = TextLine(enabled
            ? "AI 用量已开启。总开关位于「LumaDeck 设置」。"
            : "AI 用量已关闭。在「LumaDeck 设置」中开启后，可同步已选来源的用量。", 12, TextSecondary);
        state.TextWrapping = TextWrapping.Wrap;
        state.Margin = new Thickness(0, -8, 0, 20);
        _content.Children.Add(state);

        SectionTitle("用量来源");
        Group(S.Apps.Select(entry => Toggle(entry.Name, entry.Enabled, selected =>
        {
            // A newly selected source would also join any ongoing live queries.
            if (selected && S.LiveAccountQuota &&
                !Confirm("为此来源查询实时额度？",
                    $"启用 {entry.Name} 后，同步时会使用它现有的登录状态，向该客户端或对应服务商查询额度。如只想读取本地记录，请先关闭「实时查询账号额度」。",
                    "启用来源", danger: false))
            {
                ShowPage(UsageSettingsPage);
                return;
            }
            if (_app.UsageEnabled) Change(s => s.SetEnabled(entry.Id, selected));
            ShowPage(UsageSettingsPage);
        }, enabled: enabled)).ToArray());

        var sync = ActionButton("立即同步", () =>
        {
            if (_app.UsageEnabled && S.EnabledApps.Count > 0) _app.Deck.SyncNow();
        });
        sync.Style = (Style)FindResource("SettingsOutlineButton");
        sync.IsEnabled = enabled && S.EnabledApps.Count > 0;
        SectionTitle("同步", sync);
        Group(Toggle("自动同步用量", S.UsageAutoSync, v =>
            {
                if (_app.UsageEnabled) Change(s => s.UsageAutoSync = v);
                _usageState = UsageState();
            }, enabled: enabled),
            Toggle("实时查询账号额度", S.LiveAccountQuota, live =>
            {
                if (live && (!_app.UsageEnabled ||
                    !Confirm("开启实时查询账号额度？",
                        "每次手动或自动同步时，LumaDeck 会使用已有的登录状态，仅向已选客户端或对应服务商查询额度。查询可能需要联网。关闭后只读取本地记录，仍可查看历史统计和本地额度。",
                        "开启实时查询", danger: false) || !_app.UsageEnabled))
                {
                    ShowPage(UsageSettingsPage);
                    return;
                }
                Change(s => s.LiveAccountQuota = live);
                _usageState = UsageState();
            }, enabled: enabled || S.LiveAccountQuota));

        var privacy = TextLine("实时查询默认关闭。历史统计和本地额度只需本机记录。开启实时查询后，同步会使用已有的登录状态向已选客户端或对应服务商查询额度。", 12, TextSecondary);
        privacy.TextWrapping = TextWrapping.Wrap;
        privacy.Margin = new Thickness(0, -12, 0, 12);
        _content.Children.Add(privacy);
    }

    private void ShowPageCore(int page)
    {
        RememberFocus();
        double keep = page == _page ? Math.Max(_scroll.VerticalOffset, _keptOffset) : 0; _keptOffset = 0;
        _page = page;

        _content.Children.Clear();
        ClearPricingControls();
        _scroll.ScrollToTop();
        var heading = TextLine(_pages[page], 24, TextPrimary, FontWeights.SemiBold);
        heading.Margin = new Thickness(0, 0, 0, 20);
        _content.Children.Add(heading);

        switch (page)
        {
            case 0: AppearancePage(); break;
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
        if (_content.Children[^1] is Border lastGroup) lastGroup.Margin = new Thickness(lastGroup.Margin.Left, lastGroup.Margin.Top, lastGroup.Margin.Right, 0);
        // Apply the offset before the frame is drawn, so the rebuilt page never shows its top for a frame.
        if (keep > 0) { _scroll.UpdateLayout(); _scroll.ScrollToVerticalOffset(keep); _scroll.UpdateLayout(); }
        RestoreFocus();
    }
    // The scroll position of the page being rebuilt by a theme change, whose scroll viewer is replaced.
    private double _keptOffset;
    private static Path NavigationIcon(int page, string color) => Stroke(page switch
    {
        0 => "M 5,4 H 11 A 4,4 0 0 1 11,12 H 5 A 4,4 0 0 1 5,4 Z M 5,8 H 6",
        1 => "M 1,6 V 1 H 6 M 10,1 H 15 V 6 M 15,10 V 15 H 10 M 6,15 H 1 V 10 M 5,8 H 11",
        2 => "M 1,9 H 4 L 6,4 L 9,13 L 11,7 L 12,9 H 15",
        3 => "M 3,6 L 8,1 L 13,6 M 3,10 L 8,15 L 13,10",
        UsageSettingsPage => "M 2,14 H 14 M 3,11 V 7 M 8,11 V 2 M 13,11 V 5",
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
    private const double SectionTitleHeight = 20, SectionTitleOverhang = 12;
    private void SectionTitle(string title, FrameworkElement? action = null, Func<string>? help = null)
    {
        var row = new Grid { Height = SectionTitleHeight, Margin = new Thickness(0, 0, 0, action is not null && Boxed(action) ? 13 : 6) };
        row.ColumnDefinitions.Add(new ColumnDefinition()); row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        static Border Overhanging(FrameworkElement child, HorizontalAlignment side) => new()
        {
            Child = child, HorizontalAlignment = side, VerticalAlignment = VerticalAlignment.Center,
            Margin = new Thickness(0, -SectionTitleOverhang, 0, -SectionTitleOverhang)
        };
        var label = TextLine(title, 11, TextSecondary); label.VerticalAlignment = VerticalAlignment.Center;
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

    // Optional rows take their divider with them, including when hidden before the page is loaded.
    private void GroupShown(params FrameworkElement[] rows) => GroupInto(Target, rows, followVisibility: true);
    private void GroupInto(Panel host, FrameworkElement[] rows, bool followVisibility = false)
    {
        var panel = new StackPanel();
        foreach (var row in rows)
        {
            if (panel.Children.Count > 0)
            {
                var divider = new Border { Height = 1, Background = UI.Brush(_palette.RowDivider) };
                if (followVisibility) divider.SetBinding(VisibilityProperty, new System.Windows.Data.Binding(nameof(Visibility)) { Source = row });
                panel.Children.Add(divider);
            }
            panel.Children.Add(row);
        }
        host.Children.Add(new Border { Child = panel, Background = Brushes.Transparent, BorderBrush = UI.Brush(Divider), BorderThickness = new Thickness(0,1,0,0), Margin = new Thickness(0, 0, 0, 28) });
    }

    // One line per setting: the label at the left, the control at the right, an optional description underneath the label.
    private Grid Row(string title, FrameworkElement control, TextBlock? subtitle = null, Func<string>? help = null)
    {
        var row = new Grid { MinHeight = 44, Margin = new Thickness(0) };
        row.ColumnDefinitions.Add(new ColumnDefinition()); row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var labels = new StackPanel { VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, subtitle is null ? 0 : 10, 12, subtitle is null ? 0 : 10) };
        labels.Children.Add(SettingLabel(title, help));
        if (subtitle is not null) labels.Children.Add(subtitle);
        row.Children.Add(labels);
        control.VerticalAlignment = VerticalAlignment.Center; Grid.SetColumn(control, 1); row.Children.Add(control);
        return row;
    }

    // keepPreview marks the switch alone as a preview control, so a press on the rest of the row still ends the preview.
    private FrameworkElement Toggle(string title, bool value, Action<bool> changed, bool enabled = true, string? help = null, bool keepPreview = false)
    {
        var toggle = new CheckBox { Content = TextLine(title, 13, TextPrimary, FontWeights.SemiBold), Style = (Style)FindResource("SettingsToggle"), IsChecked = value, IsEnabled = enabled, VerticalAlignment = VerticalAlignment.Center };
        AutomationProperties.SetName(toggle, title); toggle.Checked += (_, _) => changed(true); toggle.Unchecked += (_, _) => changed(false);
        if (help is not null)
        {
            toggle.Content = null; toggle.Padding = new Thickness(0);
            return Row(title, toggle, help: () => help);
        }
        return new Border { Child = toggle, Padding = new Thickness(0), Height = 44 };
    }

}
