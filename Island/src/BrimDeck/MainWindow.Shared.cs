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

using System.Globalization;
namespace BrimDeck;
public partial class MainWindow
{
    private long _collapseEnds;
    private ContextMenu? _sortMenu;
    private bool ToolbarMenuOpen => _sortMenu?.IsOpen == true;
    internal static readonly DependencyProperty SuppressToolTipsProperty = DependencyProperty.RegisterAttached(
        "SuppressToolTips", typeof(bool), typeof(MainWindow), new FrameworkPropertyMetadata(false, FrameworkPropertyMetadataOptions.Inherits));
    static MainWindow()
    {
        // ToolTipOpening is a direct event. A class handler covers nested template elements as well as their controls.
        static void Suppress(object sender, ToolTipEventArgs e)
        {
            if (sender is DependencyObject element && (bool)element.GetValue(SuppressToolTipsProperty)) e.Handled = true;
        }
        EventManager.RegisterClassHandler(typeof(FrameworkElement), ToolTipService.ToolTipOpeningEvent, new ToolTipEventHandler(Suppress), true);
        EventManager.RegisterClassHandler(typeof(FrameworkContentElement), ToolTipService.ToolTipOpeningEvent, new ToolTipEventHandler(Suppress), true);
    }
    private double _pageWidth = 760, _widestPage = 760;
    // The column across the notch: its depth less ColumnPad on either side.
    private static double ColumnWidth(CollapsedShape shape)
        => Math.Max(0, (double.IsFinite(shape.Surface.Height) ? shape.Surface.Height : 0) - 2 * CollapsedLimits.ColumnPad * CompactMusicLayout.SafeScale(shape.Scale));
    private static Rect ScreenBounds(FrameworkElement element)
    {
        if (!element.IsVisible || PresentationSource.FromVisual(element) is null || element.ActualWidth <= 0 || element.ActualHeight <= 0) return Rect.Empty;
        return new Rect(element.PointToScreen(new Point()), element.PointToScreen(new Point(element.ActualWidth, element.ActualHeight)));
    }
    private static TextBlock Label(string text, double size, string color, HorizontalAlignment align, double top = 0, double left = 0) => new BrowserLabel()
    {
        Text = text, FontFamily = UI.PanelFont, FontSize = size, Foreground = UI.Brush(color), HorizontalAlignment = align, VerticalAlignment = VerticalAlignment.Center,
        TextTrimming = TextTrimming.CharacterEllipsis, TextWrapping = TextWrapping.NoWrap, Margin = new Thickness(left, top, 0, 0)
    };
    private static readonly Dictionary<(string Font, int Weight), Typeface> TypefaceCache = [];
    private static readonly Dictionary<(string Text, string Font, double Size, int Weight, double Dpi, string Culture), double> TextWidthCache = [];
    private double TextWidth(string text, double size, FontWeight weight, FontFamily? font = null)
    {
        if (string.IsNullOrEmpty(text)) return 0;
        var family = font ?? UI.PanelFont;
        string fontSource = family.Source ?? "";
        int weightCode = weight.ToOpenTypeWeight();
        double dpi = VisualTreeHelper.GetDpi(this).PixelsPerDip;
        var culture = CultureInfo.CurrentUICulture;
        var widthKey = (text, fontSource, size, weightCode, dpi, culture.Name);
        if (TextWidthCache.TryGetValue(widthKey, out double cached)) return cached;
        var key = (fontSource, weightCode);
        if (!TypefaceCache.TryGetValue(key, out var typeface))
        {
            if (TypefaceCache.Count > 64) TypefaceCache.Clear();
            typeface = new Typeface(family, FontStyles.Normal, weight, FontStretches.Normal);
            TypefaceCache[key] = typeface;
        }
        var formatted = new FormattedText(text, culture, FlowDirection.LeftToRight, typeface,
            size, Brushes.White, dpi);
        double width = formatted.WidthIncludingTrailingWhitespace;
        if (TextWidthCache.Count >= 2048) TextWidthCache.Clear();
        TextWidthCache[widthKey] = width;
        return width;
    }
    private Button PillButton(string text, bool primary, Action click)
    {
        var label = new BrowserLabel { Text = text, FontFamily = UI.PanelFont, FontSize = 12, FontWeight = primary ? FontWeights.SemiBold : FontWeights.Normal,
            Foreground = primary ? UI.Brush(Look.Hex("surface")) : UI.Brush(Look.Primary), VerticalAlignment = VerticalAlignment.Center, HorizontalAlignment = HorizontalAlignment.Center };
        var face = new SmoothBorder { Height = 26, CornerRadius = new CornerRadius(Look.Corner(13)), Padding = new Thickness(12, 0, 12, 0), Child = label,
            Background = primary ? UI.Brush(Look.Primary) : UI.Brush(Look.FillSelected) };
        var button = new Button { Content = face, Cursor = Cursors.Hand, Focusable = false, Padding = new Thickness(0), BorderThickness = new Thickness(0), Background = Brushes.Transparent };
        button.Template = new ControlTemplate(typeof(Button)) { VisualTree = new FrameworkElementFactory(typeof(ContentPresenter)) };
        // Its hover is its own (the face dims), so a theme's hover mark leaves it alone.
        button.MouseEnter += (_, _) => face.Opacity = .86;
        button.MouseLeave += (_, _) => face.Opacity = 1;
        button.Click += (_, e) => { e.Handled = true; click(); };
        button.MouseRightButtonUp += (_, e) => e.Handled = true;
        AutomationProperties.SetName(button, text);
        return button;
    }
    internal void ShowPositionedMenu(ContextMenu menu, FrameworkElement target)
    {
        if (_sortMenu is not null) _sortMenu.IsOpen = false;
        _sortMenu = menu;
        menu.PlacementTarget = target;
        UI.Scale(menu, _scale);
        // The panel does not take the foreground, so a press in another app goes to that app and the menu never learns of it:
        // the menu would stay open, and hold the panel open with it. A press outside this app's windows closes it.
        var press = new PointerPressObserver(Dispatcher, point => { if (menu.IsOpen && !WindowsHost.OwnWindowAt(point)) menu.IsOpen = false; });

        menu.Closed += (_, _) =>
        {
            press.Dispose();

            if (ReferenceEquals(_sortMenu, menu)) _sortMenu = null;
            Dispatcher.BeginInvoke(() => { if (_expanded && !_pointerInside && !ToolbarMenuOpen) PointerChanged(false); });
        };
        menu.IsOpen = true;
}
}
