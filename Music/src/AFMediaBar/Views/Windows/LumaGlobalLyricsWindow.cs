using System.Globalization;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Media.Effects;
using System.Windows.Shapes;
using System.Windows.Threading;
using AFMediaBar.Classes.Models;
using AFMediaBar.Classes.Services;
using AFMediaBar.Classes.Utils;

namespace AFMediaBar.Views.Windows;

/// <summary>
/// Pure floating desktop lyrics shown at bottom-center when windows are maximized and the bottom Dock is hidden.
/// Supports smooth VSync-coalesced drag, magnetic snap to bottom-center, lock + click-through,
/// a hover-side unlock chip, and Alt+right-click temporary unlock bypass.
/// </summary>
internal sealed class LumaGlobalLyricsWindow : Window
{
    private const double CapsuleHeightDip = 28.0;
    private const double BottomMarginDip = 4.0;
    private const double MinWidthDip = 120.0;
    private const double MaxWidthDip = 640.0;
    private const double FontSizeDip = 15.0;
    private const double HorizontalPaddingDip = 12.0;
    private const int PlayingGraceMs = 1500;
    private const int VkMenu = 0x12;

    private const int GwlExStyle = -20;
    private const int WsExToolWindow = 0x00000080;
    private const int WsExNoActivate = 0x08000000;
    private const int WsExTransparent = 0x00000020;
    private const uint SwpNoSize = 0x0001;
    private const uint SwpNoMove = 0x0002;
    private const uint SwpNoZOrder = 0x0004;
    private const uint SwpNoActivate = 0x0010;
    private const uint SwpFrameChanged = 0x0020;
    private const uint SwpNoSendChanging = 0x0400;

    private static readonly SolidColorBrush InvisibleHitBrush = new(Color.FromArgb(1, 0, 0, 0));

    [StructLayout(LayoutKind.Sequential)]
    private struct POINT { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)]
    private struct RECT { public int Left, Top, Right, Bottom; }

    [DllImport("user32.dll")]
    private static extern int GetWindowLong(nint hWnd, int nIndex);
    [DllImport("user32.dll")]
    private static extern int SetWindowLong(nint hWnd, int nIndex, int dwNewLong);
    [DllImport("user32.dll")]
    private static extern bool SetWindowPos(nint hWnd, nint hWndInsertAfter, int X, int Y, int cx, int cy, uint uFlags);
    [DllImport("user32.dll")]
    private static extern bool GetCursorPos(out POINT pt);
    [DllImport("user32.dll")]
    private static extern bool GetWindowRect(nint hWnd, out RECT rect);
    [DllImport("user32.dll")]
    private static extern short GetAsyncKeyState(int vKey);

    private readonly Grid _shell;
    private readonly Border _hoverPlate;
    private readonly TextBlock _shadowText;
    private readonly TextBlock _baseText;
    private readonly TextBlock _litText;
    private readonly RectangleGeometry _litClip;
    private readonly Grid _textHost;
    private readonly DispatcherTimer _lyricTimer;
    private readonly DispatcherTimer _hoverTimer;
    private readonly DispatcherTimer _graceTimer;
    private readonly MenuItem _lockItem;
    private readonly LockChipWindow _lockChip;

    private LumaDockState? _state;
    private LumaMusicPrefs _prefs = LumaHostBridge.LastPrefs;
    private LumaGlobalPosition? _savedPos;
    private MediaSnapshot _snapshot = MediaSnapshot.Disconnected;
    private long _lastPlayingTick;
    private long _lastLockHoverTick;
    private string _displayedText = "";
    private bool _clickThrough;
    private bool _altBypass;
    private bool _faded;
    private bool _hovering;
    private bool _dragging;
    private bool _renderingHooked;
    private bool _hasPendingDrag;
    private int _pendingDragX;
    private int _pendingDragY;
    private int _lastAppliedDragX;
    private int _lastAppliedDragY;
    private POINT _dragStartCursor;
    private POINT _dragStartWin;
    private nint _hwnd;
    private bool _closed;

    internal event Action<Rect>? OpenPanelRequested;
    internal event Action? OpenFocusRequested;
    internal event Action? OpenSettingsRequested;
    internal event Action<bool>? ToggleGlobalLockRequested;

    internal LumaGlobalLyricsWindow()
    {
        _savedPos = LumaHostBridge.LoadGlobalPosition();

        WindowStyle = WindowStyle.None;
        AllowsTransparency = true;
        Background = Brushes.Transparent;
        ShowInTaskbar = false;
        ShowActivated = false;
        Topmost = true;
        ResizeMode = ResizeMode.NoResize;
        Width = 240;
        Height = CapsuleHeightDip;
        Left = -10000;
        Top = -10000;

        var font = new FontFamily("Segoe UI Variable Display, Microsoft YaHei UI, Segoe UI");
        _shadowText = new TextBlock
        {
            FontFamily = font,
            FontSize = FontSizeDip,
            FontWeight = FontWeights.SemiBold,
            Foreground = new SolidColorBrush(Color.FromArgb(0xD8, 0x00, 0x00, 0x00)),
            VerticalAlignment = VerticalAlignment.Center,
            TextTrimming = TextTrimming.CharacterEllipsis,
            RenderTransform = new TranslateTransform(0, 0.8),
            Effect = new DropShadowEffect
            {
                BlurRadius = 6,
                ShadowDepth = 0,
                Color = Colors.Black,
                Opacity = 0.92
            }
        };
        _baseText = new TextBlock
        {
            FontFamily = font,
            FontSize = FontSizeDip,
            FontWeight = FontWeights.SemiBold,
            Foreground = new SolidColorBrush(Color.FromArgb(0xE8, 0xF3, 0xF7, 0xFF)),
            VerticalAlignment = VerticalAlignment.Center,
            TextTrimming = TextTrimming.CharacterEllipsis
        };
        _litClip = new RectangleGeometry(new Rect(0, 0, 0, CapsuleHeightDip));
        var litBrush = new LinearGradientBrush(
            new GradientStopCollection
            {
                new(Color.FromRgb(0x7C, 0xF7, 0xFF), 0.0),
                new(Color.FromRgb(0x52, 0xB8, 0xFF), 0.52),
                new(Color.FromRgb(0xA9, 0x98, 0xFF), 1.0)
            },
            new Point(0, 0.5),
            new Point(1, 0.5));
        litBrush.Freeze();
        _litText = new TextBlock
        {
            FontFamily = font,
            FontSize = FontSizeDip,
            FontWeight = FontWeights.SemiBold,
            Foreground = litBrush,
            VerticalAlignment = VerticalAlignment.Center,
            TextTrimming = TextTrimming.CharacterEllipsis,
            Clip = _litClip
        };

        _textHost = new Grid
        {
            Margin = new Thickness(HorizontalPaddingDip, 0, HorizontalPaddingDip, 0),
            VerticalAlignment = VerticalAlignment.Center,
            HorizontalAlignment = HorizontalAlignment.Center
        };
        _textHost.Children.Add(_shadowText);
        _textHost.Children.Add(_baseText);
        _textHost.Children.Add(_litText);

        _hoverPlate = new Border
        {
            CornerRadius = new CornerRadius(10),
            BorderThickness = new Thickness(1),
            Background = new SolidColorBrush(Color.FromArgb(0x78, 0x12, 0x16, 0x20)),
            BorderBrush = new SolidColorBrush(Color.FromArgb(0x30, 0xFF, 0xFF, 0xFF)),
            Opacity = 0,
            IsHitTestVisible = false
        };

        _shell = new Grid
        {
            Height = CapsuleHeightDip,
            Background = InvisibleHitBrush,
            Cursor = Cursors.SizeAll
        };
        _shell.Children.Add(_hoverPlate);
        _shell.Children.Add(_textHost);
        Content = _shell;

        _lockItem = new MenuItem { Header = "锁定位置并开启鼠标穿透", IsCheckable = true };
        _lockItem.Click += (_, _) => ToggleGlobalLockRequested?.Invoke(!_prefs.GlobalLocked);
        var menu = new ContextMenu();
        var resetItem = new MenuItem { Header = "归位到底部正中" };
        resetItem.Click += (_, _) => ResetPosition();
        var panelItem = new MenuItem { Header = "打开 3D 歌词大卡片" };
        panelItem.Click += (_, _) => OpenPanelRequested?.Invoke(GetAnchorPhysicalRect());
        var focusItem = new MenuItem { Header = "打开 29 款光影专注模式" };
        focusItem.Click += (_, _) => OpenFocusRequested?.Invoke();
        var settingsItem = new MenuItem { Header = "Melos 高级歌词与外观设置" };
        settingsItem.Click += (_, _) => OpenSettingsRequested?.Invoke();
        menu.Items.Add(_lockItem);
        menu.Items.Add(resetItem);
        menu.Items.Add(new Separator());
        menu.Items.Add(panelItem);
        menu.Items.Add(focusItem);
        menu.Items.Add(new Separator());
        menu.Items.Add(settingsItem);
        ContextMenu = menu;

        _lockChip = new LockChipWindow();
        _lockChip.UnlockClicked += () =>
        {
            _lockChip.Hide();
            ToggleGlobalLockRequested?.Invoke(false);
        };
        _lockChip.ResetClicked += ResetPosition;
        _lockChip.OpenPanelClicked += () => OpenPanelRequested?.Invoke(GetAnchorPhysicalRect());
        _lockChip.OpenFocusClicked += () => OpenFocusRequested?.Invoke();
        _lockChip.OpenSettingsClicked += () => OpenSettingsRequested?.Invoke();

        _shell.MouseEnter += (_, _) =>
        {
            _hovering = true;
            UpdateHoverPlate();
        };
        _shell.MouseLeave += (_, _) =>
        {
            _hovering = false;
            UpdateHoverPlate();
        };
        _shell.MouseLeftButtonDown += OnMouseDown;
        _shell.MouseMove += OnMouseMove;
        _shell.MouseLeftButtonUp += OnMouseUp;
        _shell.LostMouseCapture += (_, _) => EndDrag(commit: false);

        _lyricTimer = new DispatcherTimer(DispatcherPriority.Background) { Interval = TimeSpan.FromMilliseconds(33) };
        _lyricTimer.Tick += (_, _) => UpdateLyricLine();
        _hoverTimer = new DispatcherTimer(DispatcherPriority.Background) { Interval = TimeSpan.FromMilliseconds(100) };
        _hoverTimer.Tick += (_, _) => UpdateHoverAndLockAssist();
        _graceTimer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(300) };
        _graceTimer.Tick += (_, _) =>
        {
            if (!IsTrackActive())
            {
                _graceTimer.Stop();
                SyncState();
            }
        };

        Visibility = Visibility.Collapsed;
    }

    protected override void OnSourceInitialized(EventArgs e)
    {
        base.OnSourceInitialized(e);
        _hwnd = new WindowInteropHelper(this).Handle;
        ApplyWindowStyles();
        SyncState();
    }

    internal void ApplyHostState(LumaDockState state)
    {
        if (_closed) return;
        _state = state;
        SyncState();
    }

    internal void ApplyPrefs(LumaMusicPrefs prefs)
    {
        if (_closed) return;
        _prefs = prefs;
        _lockItem.IsChecked = prefs.GlobalLocked;
        SyncState();
    }

    internal void ApplySnapshot(MediaSnapshot snapshot)
    {
        if (_closed) return;
        _snapshot = snapshot;
        if (snapshot is { IsConnected: true, IsPlaying: true })
        {
            _lastPlayingTick = Environment.TickCount64;
            _graceTimer.Stop();
        }
        else if (snapshot.IsConnected && _lastPlayingTick != 0 && Environment.TickCount64 - _lastPlayingTick < PlayingGraceMs)
        {
            _graceTimer.Start();
        }

        UpdateLyricLine();
        SyncState();
    }

    internal void ResetPosition()
    {
        _savedPos = null;
        LumaHostBridge.SaveGlobalPosition(null);
        Reposition();
    }

    internal Rect GetAnchorPhysicalRect()
    {
        if (_hwnd != 0 && GetWindowRect(_hwnd, out var r))
            return new Rect(r.Left, r.Top, Math.Max(1, r.Right - r.Left), Math.Max(1, r.Bottom - r.Top));
        return new Rect(400, SystemParameters.PrimaryScreenHeight - 40, Width, Height);
    }

    private bool IsTrackActive()
    {
        if (_snapshot is not { IsConnected: true }) return false;
        if (_snapshot.IsPlaying) return true;
        return _lastPlayingTick != 0 && Environment.TickCount64 - _lastPlayingTick < PlayingGraceMs;
    }

    private bool EffectiveClickThrough => _clickThrough && !_altBypass;

    private void ApplyWindowStyles()
    {
        if (_hwnd == 0) return;
        bool passThrough = EffectiveClickThrough;
        int ex = GetWindowLong(_hwnd, GwlExStyle);
        ex |= WsExToolWindow | WsExNoActivate;
        if (passThrough) ex |= WsExTransparent;
        else ex &= ~WsExTransparent;
        SetWindowLong(_hwnd, GwlExStyle, ex);
        SetWindowPos(_hwnd, 0, 0, 0, 0, 0, SwpNoMove | SwpNoSize | SwpNoZOrder | SwpNoActivate | SwpFrameChanged);
        _shell.Background = passThrough ? Brushes.Transparent : InvisibleHitBrush;
        _shell.Cursor = passThrough ? Cursors.Arrow : Cursors.SizeAll;
        UpdateHoverPlate();
    }

    private void UpdateHoverPlate()
    {
        bool show = (!EffectiveClickThrough && (_hovering || _dragging)) || (_altBypass && _clickThrough);
        double target = show ? 1.0 : 0.0;
        var dur = TimeSpan.FromMilliseconds(show ? 120 : 180);
        _hoverPlate.BeginAnimation(OpacityProperty, new DoubleAnimation(target, dur));
    }

    private void SyncState()
    {
        if (_closed) return;
        if (_state is not { } s)
        {
            SetVisible(false);
            return;
        }

        bool wantClickThrough = _prefs.GlobalLocked || s.Fullscreen;
        if (wantClickThrough != _clickThrough)
        {
            _clickThrough = wantClickThrough;
            if (!_clickThrough || s.Fullscreen)
            {
                _altBypass = false;
                if (_lockChip.IsVisible) _lockChip.Hide();
            }
            if (_clickThrough && !_altBypass && _dragging)
                EndDrag(commit: false);
            ApplyWindowStyles();
        }
        else if (s.Fullscreen)
        {
            if (_altBypass)
            {
                _altBypass = false;
                ApplyWindowStyles();
            }
            if (_lockChip.IsVisible) _lockChip.Hide();
        }

        bool allowedMode = !s.DockVisible && ((s.Maximized && !s.Fullscreen) || (s.Fullscreen && _prefs.GlobalFullscreen));
        bool show = IsTrackActive() && _prefs.GlobalLyrics && allowedMode && !FocusLyricsWindow.IsOpen;
        SetVisible(show);
        if (show)
        {
            UpdateLyricLine();
            Reposition();
        }
    }

    private void SetVisible(bool show)
    {
        if (show)
        {
            if (!IsVisible) Show();
            if (!_lyricTimer.IsEnabled && _snapshot.IsPlaying) _lyricTimer.Start();
            bool needAssist = _clickThrough && _state is { Fullscreen: false };
            if (needAssist)
            {
                if (!_hoverTimer.IsEnabled) _hoverTimer.Start();
            }
            else
            {
                _hoverTimer.Stop();
                if (_lockChip.IsVisible) _lockChip.Hide();
                if (_altBypass)
                {
                    _altBypass = false;
                    ApplyWindowStyles();
                }
                SetHoverFade(false);
            }
        }
        else
        {
            _hovering = false;
            _altBypass = false;
            if (_lockChip.IsVisible) _lockChip.Hide();
            UpdateHoverPlate();
            _lyricTimer.Stop();
            _hoverTimer.Stop();
            SetHoverFade(false);
            if (IsVisible) Hide();
        }
    }

    private void UpdateLyricLine()
    {
        if (_closed || !IsVisible) return;
        if (!_snapshot.IsPlaying && _lyricTimer.IsEnabled)
            _lyricTimer.Stop();
        else if (_snapshot.IsPlaying && !_lyricTimer.IsEnabled)
            _lyricTimer.Start();

        var (text, progress) = ComputeLyricAndProgress();
        if (text != _displayedText)
        {
            _displayedText = text;
            _shadowText.Text = text;
            _baseText.Text = text;
            _litText.Text = text;
            double textWidth = MeasureTextWidth(text);
            double targetW = Math.Clamp(Math.Ceiling(textWidth + HorizontalPaddingDip * 2 + 4.0), MinWidthDip, MaxWidthDip);
            if (Math.Abs(Width - targetW) > 0.5)
            {
                Width = targetW;
                if (!_dragging) Reposition();
            }
        }

        double renderWidth = Math.Max(_textHost.ActualWidth, MeasureTextWidth(_displayedText));
        double maxClip = Math.Min(renderWidth, Math.Max(0, Width - HorizontalPaddingDip * 2));
        _litClip.Rect = new Rect(0, 0, Math.Clamp(maxClip * progress, 0, maxClip), CapsuleHeightDip);
    }

    private (string Text, double Progress) ComputeLyricAndProgress()
    {
        if (!_snapshot.IsConnected) return ("", 0);
        string fallback = string.IsNullOrWhiteSpace(_snapshot.Artist)
            ? _snapshot.Title
            : $"{_snapshot.Title} · {_snapshot.Artist}";

        var doc = _snapshot.Lyrics?.Document;
        if (doc is null || doc.Lines.Count == 0)
            return (fallback, 1.0);

        double rate = _snapshot.PlaybackRate > 0 ? _snapshot.PlaybackRate : 1.0;
        double pos = _snapshot.Position + _snapshot.LyricTimingOffsetTenths * 0.1;
        if (_snapshot.IsPlaying)
            pos += Math.Max(0, (DateTimeOffset.UtcNow - _snapshot.TimelineUpdatedAt).TotalSeconds) * rate;
        if (_snapshot.Duration > 0)
            pos = Math.Clamp(pos, 0, _snapshot.Duration);

        LyricLine? active = null;
        for (int i = 0; i < doc.Lines.Count; i++)
        {
            var line = doc.Lines[i];
            if (line.IsBackground || string.IsNullOrWhiteSpace(line.Text)) continue;
            if (line.Start <= pos + 0.05) active = line;
            else break;
        }
        if (active is null)
            return (fallback, 1.0);

        if (active.Words.Count > 0)
        {
            int totalChars = Math.Max(1, active.Text.Length);
            double litChars = 0;
            foreach (var word in active.Words)
            {
                if (pos >= word.End)
                {
                    litChars += word.Text.Length;
                }
                else if (pos > word.Start && word.End > word.Start)
                {
                    litChars += word.Text.Length * ((pos - word.Start) / (word.End - word.Start));
                    break;
                }
                else
                {
                    break;
                }
            }
            return (active.Text, Math.Clamp(litChars / totalChars, 0, 1));
        }

        double span = Math.Max(0.2, active.End - active.Start);
        double frac = Math.Clamp((pos - active.Start) / span, 0, 1);
        return (active.Text, frac);
    }

    private double MeasureTextWidth(string text)
    {
        if (string.IsNullOrEmpty(text)) return 0;
        var dpi = _state?.Scale ?? 1.0;
        var ft = new FormattedText(
            text,
            CultureInfo.CurrentUICulture,
            FlowDirection.LeftToRight,
            new Typeface(_litText.FontFamily, FontStyles.Normal, FontWeights.SemiBold, FontStretches.Normal),
            FontSizeDip,
            Brushes.White,
            dpi);
        return ft.WidthIncludingTrailingWhitespace;
    }

    private void Reposition()
    {
        if (_hwnd == 0 || _state is not { } s) return;
        double scale = s.Scale;
        int wPx = Math.Max(1, (int)Math.Round(Width * scale));
        int hPx = Math.Max(1, (int)Math.Round(CapsuleHeightDip * scale));

        int x, y;
        if (_savedPos is { } saved)
        {
            var monitors = MonitorUtil.GetMonitors();
            var mon = monitors.FirstOrDefault(m => string.Equals(m.deviceId, saved.DeviceId, StringComparison.OrdinalIgnoreCase));
            var area = mon.monitorArea.Width > 0 ? mon.monitorArea : new Rect(s.MonX, s.MonY, s.MonW, s.MonH);
            int maxX = Math.Max(0, (int)area.Width - wPx);
            int maxY = Math.Max(0, (int)area.Height - hPx);
            x = (int)area.Left + (int)Math.Round(maxX * Math.Clamp(saved.X, 0, 1));
            y = (int)area.Top + (int)Math.Round(maxY * Math.Clamp(saved.Y, 0, 1));
        }
        else
        {
            x = s.MonX + (s.MonW - wPx) / 2;
            y = s.MonY + s.MonH - hPx - (int)Math.Round(BottomMarginDip * scale);
        }

        SetWindowPos(_hwnd, 0, x, y, wPx, hPx, SwpNoZOrder | SwpNoActivate);
        if (_lockChip.IsVisible)
            _lockChip.PositionNextTo(new Rect(x, y, wPx, hPx), s);
    }

    private void OnMouseDown(object sender, MouseButtonEventArgs e)
    {
        if (EffectiveClickThrough) return;
        if (e.ClickCount == 2)
        {
            OpenPanelRequested?.Invoke(GetAnchorPhysicalRect());
            e.Handled = true;
            return;
        }
        if (_hwnd == 0 || !GetCursorPos(out _dragStartCursor) || !GetWindowRect(_hwnd, out var r))
            return;
        _dragStartWin = new POINT { X = r.Left, Y = r.Top };
        _lastAppliedDragX = r.Left;
        _lastAppliedDragY = r.Top;
        _pendingDragX = r.Left;
        _pendingDragY = r.Top;
        _hasPendingDrag = false;
        _dragging = true;
        UpdateHoverPlate();
        _shell.CaptureMouse();
        if (!_renderingHooked)
        {
            _renderingHooked = true;
            CompositionTarget.Rendering += OnDragRenderFrame;
        }
        e.Handled = true;
    }

    private void OnMouseMove(object sender, MouseEventArgs e)
    {
        if (!_dragging || _hwnd == 0 || !GetCursorPos(out var cur)) return;
        _pendingDragX = _dragStartWin.X + (cur.X - _dragStartCursor.X);
        _pendingDragY = _dragStartWin.Y + (cur.Y - _dragStartCursor.Y);
        _hasPendingDrag = true;
    }

    private void OnDragRenderFrame(object? sender, EventArgs e)
    {
        if (!_dragging || _hwnd == 0 || !_hasPendingDrag) return;
        _hasPendingDrag = false;
        if (_pendingDragX == _lastAppliedDragX && _pendingDragY == _lastAppliedDragY) return;
        _lastAppliedDragX = _pendingDragX;
        _lastAppliedDragY = _pendingDragY;
        SetWindowPos(_hwnd, 0, _pendingDragX, _pendingDragY, 0, 0, SwpNoSize | SwpNoZOrder | SwpNoActivate | SwpNoSendChanging);
    }

    private void OnMouseUp(object sender, MouseButtonEventArgs e) => EndDrag(commit: true);

    private void EndDrag(bool commit)
    {
        if (!_dragging) return;
        _dragging = false;
        if (_renderingHooked)
        {
            _renderingHooked = false;
            CompositionTarget.Rendering -= OnDragRenderFrame;
        }
        if (commit && _hasPendingDrag && _hwnd != 0 && (_pendingDragX != _lastAppliedDragX || _pendingDragY != _lastAppliedDragY))
        {
            _lastAppliedDragX = _pendingDragX;
            _lastAppliedDragY = _pendingDragY;
            SetWindowPos(_hwnd, 0, _pendingDragX, _pendingDragY, 0, 0, SwpNoSize | SwpNoZOrder | SwpNoActivate | SwpNoSendChanging);
        }
        _hasPendingDrag = false;

        UpdateHoverPlate();
        if (_shell.IsMouseCaptured) _shell.ReleaseMouseCapture();
        if (!commit || _hwnd == 0 || _state is not { } s || !GetWindowRect(_hwnd, out var r))
            return;

        double scale = s.Scale;
        int wPx = Math.Max(1, r.Right - r.Left);
        int hPx = Math.Max(1, r.Bottom - r.Top);
        int centerX = r.Left + wPx / 2;
        int primaryCenterX = s.MonX + s.MonW / 2;
        int distBottom = (s.MonY + s.MonH) - r.Bottom;

        // Magnetic snap back to exact bottom-center when released near it.
        if (Math.Abs(centerX - primaryCenterX) <= 18 * scale && distBottom >= -8 * scale && distBottom <= 48 * scale)
        {
            _savedPos = null;
            LumaHostBridge.SaveGlobalPosition(null);
            Reposition();
            return;
        }

        var mon = MonitorUtil.GetMonitor(_hwnd);
        var area = mon.monitorArea.Width > 0 ? mon.monitorArea : new Rect(s.MonX, s.MonY, s.MonW, s.MonH);
        double maxX = Math.Max(1, area.Width - wPx);
        double maxY = Math.Max(1, area.Height - hPx);
        double nx = Math.Clamp((r.Left - area.Left) / maxX, 0, 1);
        double ny = Math.Clamp((r.Top - area.Top) / maxY, 0, 1);
        _savedPos = new LumaGlobalPosition(mon.deviceId ?? "", nx, ny);
        LumaHostBridge.SaveGlobalPosition(_savedPos);
    }

    private void UpdateHoverAndLockAssist()
    {
        if (_closed || !IsVisible || !_clickThrough || _hwnd == 0 || _state is not { Fullscreen: false } s)
        {
            if (_lockChip.IsVisible) _lockChip.Hide();
            if (_altBypass)
            {
                _altBypass = false;
                ApplyWindowStyles();
            }
            SetHoverFade(false);
            return;
        }

        if (!GetCursorPos(out var pt) || !GetWindowRect(_hwnd, out var r))
            return;

        var lyricsRect = new Rect(r.Left, r.Top, Math.Max(1, r.Right - r.Left), Math.Max(1, r.Bottom - r.Top));
        bool overLyrics = pt.X >= r.Left && pt.X <= r.Right && pt.Y >= r.Top && pt.Y <= r.Bottom;

        bool overChipOrBridge = false;
        if (_lockChip.IsVisible && _lockChip.GetPhysicalRect() is { } cr)
        {
            bool overChip = pt.X >= cr.Left - 4 && pt.X <= cr.Right + 4 && pt.Y >= cr.Top - 4 && pt.Y <= cr.Bottom + 4;
            double gapLeft = Math.Min(lyricsRect.Right, cr.Right);
            double gapRight = Math.Max(lyricsRect.Left, cr.Left);
            double gapTop = Math.Min(lyricsRect.Top, cr.Top);
            double gapBottom = Math.Max(lyricsRect.Bottom, cr.Bottom);
            bool overBridge = pt.X >= gapLeft && pt.X <= gapRight && pt.Y >= gapTop && pt.Y <= gapBottom;
            overChipOrBridge = overChip || overBridge;
        }

        bool altHeld = (GetAsyncKeyState(VkMenu) & 0x8000) != 0;
        bool menuOpen = ContextMenu is { IsOpen: true };
        bool wantBypass = (overLyrics && altHeld) || menuOpen || _dragging;
        if (wantBypass != _altBypass)
        {
            _altBypass = wantBypass;
            ApplyWindowStyles();
        }

        SetHoverFade(overLyrics && _prefs.GlobalHoverFade && !_altBypass);

        if (overLyrics || overChipOrBridge || _lockChip.IsMenuOpen)
        {
            _lastLockHoverTick = Environment.TickCount64;
            _lockChip.PositionNextTo(lyricsRect, s);
            if (!_lockChip.IsVisible)
                _lockChip.Show();
        }
        else if (_lockChip.IsVisible && Environment.TickCount64 - _lastLockHoverTick >= 450)
        {
            _lockChip.Hide();
        }
    }

    private void SetHoverFade(bool fade)
    {
        if (_faded == fade) return;
        _faded = fade;
        BeginAnimation(OpacityProperty, new DoubleAnimation(fade ? 0.14 : 1.0, TimeSpan.FromMilliseconds(160)));
    }

    protected override void OnClosed(EventArgs e)
    {
        _closed = true;
        if (_renderingHooked)
        {
            _renderingHooked = false;
            CompositionTarget.Rendering -= OnDragRenderFrame;
        }
        _lyricTimer.Stop();
        _hoverTimer.Stop();
        _graceTimer.Stop();
        _lockChip.Close();
        base.OnClosed(e);
    }

    /// <summary>
    /// Small clickable padlock chip shown beside locked desktop lyrics on hover so users
    /// can always unlock with one left-click or right-click menu while lyrics stay click-through.
    /// </summary>
    private sealed class LockChipWindow : Window
    {
        private const double ChipSizeDip = 24.0;
        private nint _chipHwnd;
        private readonly ContextMenu _menu;

        internal event Action? UnlockClicked;
        internal event Action? ResetClicked;
        internal event Action? OpenPanelClicked;
        internal event Action? OpenFocusClicked;
        internal event Action? OpenSettingsClicked;

        internal bool IsMenuOpen => _menu.IsOpen;

        internal LockChipWindow()
        {
            WindowStyle = WindowStyle.None;
            AllowsTransparency = true;
            Background = Brushes.Transparent;
            ShowInTaskbar = false;
            ShowActivated = false;
            Topmost = true;
            ResizeMode = ResizeMode.NoResize;
            Width = ChipSizeDip;
            Height = ChipSizeDip;
            Left = -10000;
            Top = -10000;

            var padlock = new Path
            {
                Data = Geometry.Parse("M 4,6 L 4,4.5 C 4,2.6 5.4,1.2 7,1.2 C 8.6,1.2 10,2.6 10,4.5 L 10,6 M 2.5,6 L 11.5,6 C 12.1,6 12.5,6.4 12.5,7 L 12.5,11.5 C 12.5,12.1 12.1,12.5 11.5,12.5 L 2.5,12.5 C 1.9,12.5 1.5,12.1 1.5,11.5 L 1.5,7 C 1.5,6.4 1.9,6 2.5,6 Z"),
                Stroke = new SolidColorBrush(Color.FromRgb(0xF2, 0xF6, 0xFF)),
                StrokeThickness = 1.35,
                StrokeLineJoin = PenLineJoin.Round,
                StrokeStartLineCap = PenLineCap.Round,
                StrokeEndLineCap = PenLineCap.Round,
                Stretch = Stretch.Uniform,
                Width = 12,
                Height = 12,
                HorizontalAlignment = HorizontalAlignment.Center,
                VerticalAlignment = VerticalAlignment.Center
            };

            var chip = new Border
            {
                Width = ChipSizeDip,
                Height = ChipSizeDip,
                CornerRadius = new CornerRadius(ChipSizeDip * 0.5),
                Background = new SolidColorBrush(Color.FromArgb(0xCC, 0x14, 0x19, 0x23)),
                BorderBrush = new SolidColorBrush(Color.FromArgb(0x40, 0xFF, 0xFF, 0xFF)),
                BorderThickness = new Thickness(1),
                Cursor = Cursors.Hand,
                ToolTip = "左键解锁桌面歌词 · 右键打开菜单",
                Child = padlock
            };
            chip.MouseLeftButtonUp += (_, e) =>
            {
                e.Handled = true;
                UnlockClicked?.Invoke();
            };
            Content = chip;

            _menu = new ContextMenu();
            var unlockItem = new MenuItem { Header = "取消锁定（允许拖动与右键）" };
            unlockItem.Click += (_, _) => UnlockClicked?.Invoke();
            var resetItem = new MenuItem { Header = "归位到底部正中" };
            resetItem.Click += (_, _) => ResetClicked?.Invoke();
            var panelItem = new MenuItem { Header = "打开 3D 歌词大卡片" };
            panelItem.Click += (_, _) => OpenPanelClicked?.Invoke();
            var focusItem = new MenuItem { Header = "打开 29 款光影专注模式" };
            focusItem.Click += (_, _) => OpenFocusClicked?.Invoke();
            var settingsItem = new MenuItem { Header = "Melos 高级歌词与外观设置" };
            settingsItem.Click += (_, _) => OpenSettingsClicked?.Invoke();
            _menu.Items.Add(unlockItem);
            _menu.Items.Add(resetItem);
            _menu.Items.Add(new Separator());
            _menu.Items.Add(panelItem);
            _menu.Items.Add(focusItem);
            _menu.Items.Add(new Separator());
            _menu.Items.Add(settingsItem);
            chip.ContextMenu = _menu;
        }

        protected override void OnSourceInitialized(EventArgs e)
        {
            base.OnSourceInitialized(e);
            _chipHwnd = new WindowInteropHelper(this).Handle;
            if (_chipHwnd != 0)
            {
                int ex = GetWindowLong(_chipHwnd, GwlExStyle);
                SetWindowLong(_chipHwnd, GwlExStyle, (ex | WsExToolWindow | WsExNoActivate) & ~WsExTransparent);
            }
        }

        internal Rect? GetPhysicalRect()
        {
            if (_chipHwnd == 0 || !IsVisible || !GetWindowRect(_chipHwnd, out var r))
                return null;
            return new Rect(r.Left, r.Top, Math.Max(1, r.Right - r.Left), Math.Max(1, r.Bottom - r.Top));
        }

        internal void PositionNextTo(Rect lyricsRect, LumaDockState state)
        {
            double scale = state.Scale;
            int sizePx = Math.Max(1, (int)Math.Round(ChipSizeDip * scale));
            int gapPx = Math.Max(2, (int)Math.Round(6.0 * scale));
            int x = (int)Math.Round(lyricsRect.Right + gapPx);
            if (x + sizePx > state.MonX + state.MonW - 4)
                x = Math.Max(state.MonX + 4, (int)Math.Round(lyricsRect.Left - sizePx - gapPx));
            int y = (int)Math.Round(lyricsRect.Top + (lyricsRect.Height - sizePx) * 0.5);
            if (_chipHwnd != 0)
            {
                SetWindowPos(_chipHwnd, 0, x, y, sizePx, sizePx, SwpNoZOrder | SwpNoActivate | SwpNoSendChanging);
            }
            else
            {
                Left = x / scale;
                Top = y / scale;
            }
        }
    }
}
