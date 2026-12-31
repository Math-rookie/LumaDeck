using BrimDeck.Core;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Shapes;
using System.Windows.Shell;

namespace BrimDeck;

public sealed partial class SettingsWindow
{
    // Rust supplies the resolved palette. The island preview keeps its own theme.
    private sealed record DockLook(bool Dark, bool Glass, bool Live, bool Contrast, double Scale, double Corners, string Font,
        string Surface, string SurfaceBottom, string Opaque, string Rim, string RimBottom, string Text, string Dim,
        string Faint, string Card, string Track, string Line, string Hover, string Accent, string OnAccent, string Raised);

    private DockLook? _look;
    private TextBlock _heading = null!;
    private TextBox _filter = null!;
    private readonly Native.DockSettingsChrome _chrome;
    private double _zoom = 1;
    private static Color ColorOf(string color) => (Color)ColorConverter.ConvertFromString(color);
    private Brush Ink(string key) => (Brush)FindResource("Dock" + key);
    private static LinearGradientBrush Gradient(string top, string bottom) =>
        new(ColorOf(top), ColorOf(bottom), 90);

    private void UseDockPalette()
    {
        _palette = new(_look?.Dark ?? SettingsPalette.IsDark(S.Theme));
        _palette.Apply(Resources);
        void Put(string name, string value) => Resources[name] = UI.Brush(value);
        Put("DockText", TextPrimary); Put("DockDim", TextSecondary); Put("DockFaint", TextTertiary);
        Put("SettingsTextPrimary", TextPrimary); Put("SettingsTextSecondary", TextSecondary);
        Put("DockAccent", _look?.Accent ?? _palette.Accent);
        Put("DockAccentText", _look?.OnAccent ?? (_palette.Dark ? "#10131A" : "#FFFFFF"));
        Put("DockCard", _look?.Card ?? (_palette.Dark ? "#12FFFFFF" : "#10000000"));
        Put("DockLine", _look?.Line ?? Divider);
        Put("DockTrack", _look?.Track ?? (_palette.Dark ? "#27FFFFFF" : "#19000000"));
        Put("DockSelected", _look?.Raised ?? (_palette.Dark ? "#39FFFFFF" : "#DBFFFFFF"));
        Put("DockHover", _look?.Hover ?? (_palette.Dark ? "#12FFFFFF" : "#0C000000"));
        Foreground = Ink("Text");
        FontFamily = SettingsFont(UiFontRole.Panel);
    }

    private const double ShellWidth = 880, ShellHeight = 620;
    private void FitDock(bool reposition)
    {
        var (_, work, dpi) = Native.WindowsHost.CursorScreen();
        double w = work.Width / dpi, h = work.Height / dpi;
        double desired = Math.Clamp((_look?.Scale ?? 100) / 100, .65, 2);
        // Keep the content and price grid usable on small screens. Short windows
        // scroll their pages and navigation independently.
        _zoom = Math.Min(desired, Math.Min((w - 24) / ShellWidth, (h - 24) / 500));
        _zoom = Math.Max(.25, _zoom);
        Width = Math.Round(ShellWidth * _zoom);
        Height = Math.Round(Math.Min(ShellHeight * _zoom, h - Math.Min(90, h * .08)));
        if (RootVisual is Border { Child: FrameworkElement body })
            body.LayoutTransform = new ScaleTransform(_zoom, _zoom);
        if (reposition && IsLoaded && WindowState == WindowState.Normal)
        {
            Left = work.X / dpi + (w - Width) / 2;
            Top = work.Y / dpi + Math.Max(0, (h - Height) / 2 - 12 * _zoom);
        }
        RefreshBackdrop();
    }

    // The background reaches the outer curve. The rim is one physical pixel,
    // offset inward by half its width, exactly like Dock's composition shape.
    private sealed class DockFrame : Border
    {
        protected override void OnRender(DrawingContext dc)
        {
            var bounds = new Rect(RenderSize);
            double r = CornerRadius.TopLeft;
            dc.DrawRoundedRectangle(Background, null, bounds, r, r);
            if (BorderBrush is null) return;
            double px = 1 / VisualTreeHelper.GetDpi(this).DpiScaleX;
            if (bounds.Width <= px || bounds.Height <= px) return;
            bounds.Inflate(-px / 2, -px / 2);
            r = Math.Max(0, r - px / 2);
            dc.DrawRoundedRectangle(null, new Pen(BorderBrush, px), bounds, r, r);
        }
    }

    private void RefreshBackdrop()
    {
        if (RootVisual is not DockFrame frame) return;
        double radius = 28 * _zoom * Math.Clamp((_look?.Corners ?? 100) / 100, 0, 1);
        bool glass = _chrome.Update(_look is { Glass: true, Live: true, Contrast: false }, radius, _zoom);
        frame.CornerRadius = new CornerRadius(radius);
        frame.Background = glass && _look is not null ? Gradient(_look.Surface, _look.SurfaceBottom)
            : UI.Brush(_look?.Opaque ?? Surface);
        frame.BorderBrush = _look is null ? UI.Brush(_palette.Border) : Gradient(_look.Rim, _look.RimBottom);
        frame.InvalidateVisual();
    }

    private void RebuildThemeCore()
    {
        RememberFocus(rebuildingNavigation: true);
        _keptOffset = _scroll?.VerticalOffset ?? 0;
        string query = _filter?.Text ?? "";
        bool typing = _filter?.IsKeyboardFocused == true;
        Title = "LumaDeck 设置";
        UseDockPalette();
        _navigation.Children.Clear();
        _content.Children.Clear();
        if (_navigation.Parent is ScrollViewer oldNavigation) oldNavigation.Content = null;
        if (_scroll is not null) _scroll.Content = null;
        if (_status.Parent is Panel oldStatus) oldStatus.Children.Remove(_status);
        var shell = new Grid();
        shell.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(216) });
        shell.ColumnDefinitions.Add(new ColumnDefinition());

        var left = new DockPanel { Margin = new Thickness(12, 14, 12, 14) };
        var brand = DockBrand();
        DockPanel.SetDock(brand, Dock.Top);
        left.Children.Add(brand);
        var search = SettingsSearch(query);
        DockPanel.SetDock(search, Dock.Top);
        left.Children.Add(search);
        BuildNavigation();
        var nav = new ScrollViewer { Style = (Style)FindResource("SettingsPageScrollViewer"), Focusable = false,
            VerticalScrollBarVisibility = ScrollBarVisibility.Auto, HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled,
            Content = _navigation, Margin = new Thickness(0, 0, -16, 0) };
        left.Children.Add(nav);
        shell.Children.Add(left);
        shell.Children.Add(new Border { Background = Ink("Line"), Width = 1, HorizontalAlignment = HorizontalAlignment.Right, Margin = new Thickness(0, 16, 0, 16) });

        var right = new DockPanel { Margin = new Thickness(26, 16, 26, 16) };
        Grid.SetColumn(right, 1);
        shell.Children.Add(right);
        var title = new Grid { Height = 42, Margin = new Thickness(0, 0, 0, 8) };
        _heading = TextLine("", 20, TextPrimary, FontWeights.SemiBold);
        _heading.VerticalAlignment = VerticalAlignment.Center;
        title.Children.Add(_heading);
        var close = WindowButton("close", "关闭设置", Close, true);
        close.Style = (Style)FindResource("DockClose");
        close.Margin = new Thickness(0);
        close.Width = close.Height = 32;
        close.HorizontalAlignment = HorizontalAlignment.Right;
        title.Children.Add(close);
        DockPanel.SetDock(title, Dock.Top);
        right.Children.Add(title);
        _status.Margin = new Thickness(4, 0, 4, 8);
        _status.FontSize = 12;
        _status.SetResourceReference(TextBlock.ForegroundProperty, "SettingsError");
        DockPanel.SetDock(_status, Dock.Top);
        right.Children.Add(_status);
        _scroll = new ScrollViewer { Style = (Style)FindResource("SettingsPageScrollViewer"), Content = _content,
            VerticalScrollBarVisibility = ScrollBarVisibility.Auto, HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled,
            Margin = new Thickness(0, 0, -16, 0), Focusable = false };
        right.Children.Add(_scroll);
        var frame = new DockFrame { Child = shell, Padding = new Thickness(1), Focusable = true, FocusVisualStyle = null };
        KeyboardNavigation.SetIsTabStop(frame, false);
        RadioGroups.Use();
        RadioGroups.SetEnabled(frame, true);
        RootVisual = frame;
        Content = frame;
        FitDock(false);
        ShowPage(_page);
        PaletteChanged?.Invoke();
        if (typing && _filter is not null) { _filter.Focus(); _filter.CaretIndex = _filter.Text.Length; }
    }

    private FrameworkElement DockBrand()
    {
        var logo = new Canvas { Width = 22, Height = 20, Margin = new Thickness(8, 0, 10, 0) };
        string[] colors = _palette.Dark ? ["#67E6C7","#72DBDD","#82CAFF"] : ["#087664","#0E7080","#1768A5"];
        foreach (var (i, x, y, h) in new[] { (0, 2.5, 6, 11), (1, 8.5, 1, 18), (2, 14.5, 3, 11) })
        {
            var bar = new Rectangle { Width = 5, Height = h, RadiusX = 2.5, RadiusY = 2.5,
                Fill = _look?.Contrast == true ? Ink("Text") : UI.Brush(colors[i]) };
            Canvas.SetLeft(bar, x); Canvas.SetTop(bar, y);
            logo.Children.Add(bar);
        }
        var brand = new StackPanel { Height = 46, Orientation = Orientation.Horizontal, Margin = new Thickness(0, 0, 0, 4) };
        brand.Children.Add(logo);
        var label = TextLine("LumaDeck", 15, TextPrimary, FontWeights.SemiBold);
        label.VerticalAlignment = VerticalAlignment.Center;
        brand.Children.Add(label);
        return brand;
    }
}
