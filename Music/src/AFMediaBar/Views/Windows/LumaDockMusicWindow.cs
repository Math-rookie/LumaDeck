using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Shapes;
using System.Windows.Threading;
using AFMediaBar.Classes.Abstractions;
using AFMediaBar.Classes.Models;
using AFMediaBar.Classes.Models.Layout;
using AFMediaBar.Classes.Services;
using AFMediaBar.Classes.Services.Audio;
using AFMediaBar.Classes.Settings;
using AFMediaBar.Classes.Utils;
using AFMediaBar.Components;
using AFMediaBar.ViewModels.Windows;

namespace AFMediaBar.Views.Windows;

/// <summary>
/// Dock-aligned music capsule hosted under LumaDeck.
/// Hidden when disconnected, shrinks to a circular resume button when paused,
/// expands to a stable fixed width when playing, and drags smoothly along the Dock baseline without snapping.
/// </summary>
internal sealed class LumaDockMusicWindow : Window
{
    private const int GwlExStyle = -20;
    private const int WsExToolWindow = 0x00000080;
    private const int WsExNoActivate = 0x08000000;
    private const uint SwpNoSize = 0x0001;
    private const uint SwpNoZOrder = 0x0004;
    private const uint SwpNoActivate = 0x0010;
    private const uint SwpNoSendChanging = 0x0400;
    private const int PlayingGraceMs = 1500;
    private const double EdgeMarginDip = 8.0;
    private const double FixedExpandedWidthDip = 264.0;
    private const double MinExpandedWidthDip = 180.0;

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

    private readonly MainWindowViewModel _viewModel;
    private readonly AudioMonitorService _audioMonitor;
    private readonly GlobalInteractionRouter _interactionRouter;
    private readonly Border _shell;
    private readonly Grid _contentHost;
    private readonly TaskBarMediaControl _control;
    private readonly Grid _collapsedButton;
    private readonly Border _collapsedCoverHost;
    private readonly Image _collapsedCover;
    private readonly EllipseGeometry _collapsedCoverClip;
    private readonly Path _collapsedNoteGlyph;
    private readonly Border _collapsedHoverOverlay;
    private readonly DispatcherTimer _spectrumTimer;
    private readonly DispatcherTimer _graceTimer;
    private readonly float[] _spectrumBands = new float[SpectrumComponentSettings.MaximumBandCount];
    private readonly MenuItem _lockItem;

    private LumaDockState? _state;
    private LumaMusicPrefs _prefs = LumaHostBridge.LastPrefs;
    private LumaDockMusicPosition? _savedDockPos;
    private MediaSnapshot _snapshot = MediaSnapshot.Disconnected;
    private long _lastPlayingTick;
    private long _suppressControlClickUntil;
    private double _currentWidthDip = FixedExpandedWidthDip;
    private double _appliedControlWidthDip = -1;
    private int _lastPlacedX = int.MinValue;
    private int _lastPlacedY;
    private int _lastPlacedW;
    private int _lastPlacedH;
    private nint _hwnd;
    private bool _closed;
    private bool _surfaceActive;
    private bool _collapsedMode;
    private bool _pressPending;
    private bool _dragging;
    private bool _renderingHooked;
    private bool _hasPendingDragX;
    private int _dragY;
    private int _dragMinX;
    private int _dragMaxX;
    private int _pendingDragX;
    private int _lastAppliedDragX;
    private POINT _dragStartCursor;
    private POINT _dragStartWin;

    internal event Action<Rect>? OpenPanelRequested;
    internal event Action? OpenFocusRequested;
    internal event Action? OpenSettingsRequested;
    internal event Action? ResetGlobalPosRequested;
    internal event Action<bool>? ToggleGlobalLockRequested;

    internal LumaDockMusicWindow(
        MainWindowViewModel viewModel,
        AudioMonitorService audioMonitor,
        GlobalInteractionRouter interactionRouter)
    {
        _viewModel = viewModel;
        _audioMonitor = audioMonitor;
        _interactionRouter = interactionRouter;
        _savedDockPos = LumaHostBridge.LoadDockMusicPosition();

        WindowStyle = WindowStyle.None;
        AllowsTransparency = true;
        Background = Brushes.Transparent;
        ShowInTaskbar = false;
        ShowActivated = false;
        Topmost = true;
        ResizeMode = ResizeMode.NoResize;
        Width = FixedExpandedWidthDip;
        Height = 40;
        Left = -10000;
        Top = -10000;

        _control = new TaskBarMediaControl
        {
            HorizontalAlignment = HorizontalAlignment.Stretch,
            VerticalAlignment = VerticalAlignment.Stretch
        };
        _control.SuppressedClickSource = () => Environment.TickCount64 < _suppressControlClickUntil;

        _collapsedCoverClip = new EllipseGeometry(new Point(17, 17), 17, 17);
        _collapsedCover = new Image
        {
            Stretch = Stretch.UniformToFill,
            Clip = _collapsedCoverClip,
            Visibility = Visibility.Collapsed
        };
        _collapsedNoteGlyph = new Path
        {
            Data = Geometry.Parse("M 9,3 L 9,12.2 C 8.4,11.8 7.6,11.6 6.8,11.6 C 4.9,11.6 3.4,12.9 3.4,14.5 C 3.4,16.1 4.9,17.4 6.8,17.4 C 8.7,17.4 10.2,16.1 10.2,14.5 L 10.2,6.4 L 15.6,5.2 L 15.6,10.6 C 15.0,10.2 14.2,10.0 13.4,10.0 C 11.5,10.0 10.0,11.3 10.0,12.9 C 10.0,14.5 11.5,15.8 13.4,15.8 C 15.3,15.8 16.8,14.5 16.8,12.9 L 16.8,1.5 Z"),
            Stretch = Stretch.Uniform,
            Width = 16,
            Height = 16,
            HorizontalAlignment = HorizontalAlignment.Center,
            VerticalAlignment = VerticalAlignment.Center
        };
        _collapsedCoverHost = new Border
        {
            Width = 34,
            Height = 34,
            CornerRadius = new CornerRadius(17),
            HorizontalAlignment = HorizontalAlignment.Center,
            VerticalAlignment = VerticalAlignment.Center,
            Child = _collapsedCover
        };
        var playGlyph = new Path
        {
            Data = Geometry.Parse("M 0,0 L 11,6.5 L 0,13 Z"),
            Fill = Brushes.White,
            HorizontalAlignment = HorizontalAlignment.Center,
            VerticalAlignment = VerticalAlignment.Center,
            Margin = new Thickness(2, 0, 0, 0)
        };
        _collapsedHoverOverlay = new Border
        {
            CornerRadius = new CornerRadius(20),
            Background = new SolidColorBrush(Color.FromArgb(0x9C, 0x0C, 0x10, 0x18)),
            Opacity = 0,
            IsHitTestVisible = false,
            Child = playGlyph
        };
        _collapsedButton = new Grid
        {
            Background = Brushes.Transparent,
            Visibility = Visibility.Collapsed,
            Cursor = Cursors.Hand,
            ToolTip = "点击继续播放 · 按住可左右拖动"
        };
        _collapsedButton.Children.Add(_collapsedNoteGlyph);
        _collapsedButton.Children.Add(_collapsedCoverHost);
        _collapsedButton.Children.Add(_collapsedHoverOverlay);
        _collapsedButton.MouseEnter += (_, _) => SetCollapsedHover(true);
        _collapsedButton.MouseLeave += (_, _) => SetCollapsedHover(false);
        _collapsedButton.MouseWheel += OnCollapsedWheel;

        _contentHost = new Grid();
        _contentHost.Children.Add(_control);
        _contentHost.Children.Add(_collapsedButton);

        _shell = new Border
        {
            CornerRadius = new CornerRadius(20),
            BorderThickness = new Thickness(1),
            Child = _contentHost,
            ClipToBounds = true
        };
        Content = _shell;

        _shell.PreviewMouseLeftButtonDown += OnShellPreviewMouseDown;
        _shell.PreviewMouseMove += OnShellPreviewMouseMove;
        _shell.PreviewMouseLeftButtonUp += OnShellPreviewMouseUp;
        _shell.LostMouseCapture += (_, _) => EndDrag(commit: false);

        _lockItem = new MenuItem { Header = "锁定全局歌词位置（鼠标穿透）", IsCheckable = true };
        _lockItem.Click += (_, _) => ToggleGlobalLockRequested?.Invoke(!_prefs.GlobalLocked);

        var menu = new ContextMenu();
        var openPanel = new MenuItem { Header = "打开 3D 歌词大卡片" };
        openPanel.Click += (_, _) => RaiseOpenPanel();
        var openFocus = new MenuItem { Header = "打开 29 款光影专注模式" };
        openFocus.Click += (_, _) => OpenFocusRequested?.Invoke();
        var resetDockPos = new MenuItem { Header = "音乐胶囊恢复默认左下位置" };
        resetDockPos.Click += (_, _) => ResetDockPosition();
        var resetPos = new MenuItem { Header = "全局歌词归位到底部正中" };
        resetPos.Click += (_, _) => ResetGlobalPosRequested?.Invoke();
        var openSettings = new MenuItem { Header = "Melos 高级歌词与外观设置" };
        openSettings.Click += (_, _) => OpenSettingsRequested?.Invoke();
        menu.Items.Add(openPanel);
        menu.Items.Add(openFocus);
        menu.Items.Add(new Separator());
        menu.Items.Add(resetDockPos);
        menu.Items.Add(_lockItem);
        menu.Items.Add(resetPos);
        menu.Items.Add(new Separator());
        menu.Items.Add(openSettings);
        ContextMenu = menu;

        _control.RequestPlaybackAsync = viewModel.SetPlaybackAsync;
        _control.SkipPreviousRequested += (_, _) => Execute(viewModel.SkipPreviousCommand);
        _control.SkipNextRequested += (_, _) => Execute(viewModel.SkipNextCommand);
        _control.ActivateSourceRequested += (_, _) => Execute(viewModel.ActivateMediaSourceCommand);
        _control.OpenFullPanelRequested += (_, _) => RaiseOpenPanel();
        _control.WheelRequested += OnWheelRequested;
        _control.ApplyLayout(WindowMode.Taskbar, LayoutOrientation.Horizontal);
        _control.ApplyAppearanceSettings();

        _spectrumTimer = new DispatcherTimer(DispatcherPriority.Background)
        {
            Interval = TimeSpan.FromMilliseconds(33)
        };
        _spectrumTimer.Tick += OnSpectrumTick;

        _graceTimer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(300) };
        _graceTimer.Tick += (_, _) =>
        {
            if (!IsTrackPlaying())
            {
                _graceTimer.Stop();
                SyncVisibilityAndBounds();
            }
        };

        ApplyChrome(true, 100, 40, collapsed: false);
        Visibility = Visibility.Collapsed;
    }

    protected override void OnSourceInitialized(EventArgs e)
    {
        base.OnSourceInitialized(e);
        _hwnd = new WindowInteropHelper(this).Handle;
        if (_hwnd != 0)
        {
            int ex = GetWindowLong(_hwnd, GwlExStyle);
            SetWindowLong(_hwnd, GwlExStyle, ex | WsExToolWindow | WsExNoActivate);
        }
        SyncVisibilityAndBounds();
    }

    internal Rect GetAnchorPhysicalRect()
    {
        if (_hwnd == 0 || !IsVisible)
        {
            if (_state is { } s)
            {
                double x = s.MonX + s.SlotLeftDip * s.Scale;
                double w = Math.Max(40, Math.Min(_currentWidthDip, s.SlotRightDip - s.SlotLeftDip)) * s.Scale;
                double h = s.HeightDip * s.Scale;
                double y = s.MonY + (s.BottomDip - s.HeightDip) * s.Scale;
                return new Rect(x, y, w, h);
            }
            return new Rect(16, SystemParameters.PrimaryScreenHeight - 50, FixedExpandedWidthDip, 40);
        }
        if (GetWindowRect(_hwnd, out var r))
            return new Rect(r.Left, r.Top, Math.Max(1, r.Right - r.Left), Math.Max(1, r.Bottom - r.Top));
        var pt = PointToScreen(new Point(0, 0));
        var br = PointToScreen(new Point(ActualWidth, ActualHeight));
        return new Rect(pt.X, pt.Y, Math.Max(1, br.X - pt.X), Math.Max(1, br.Y - pt.Y));
    }

    internal void ResetDockPosition()
    {
        _savedDockPos = null;
        _lastPlacedX = int.MinValue;
        LumaHostBridge.SaveDockMusicPosition(null);
        SyncVisibilityAndBounds();
    }

    internal void ApplyHostState(LumaDockState state)
    {
        if (_closed) return;
        _state = state;
        ApplyChrome(state.Dark, state.CornerPct, state.HeightDip, _collapsedMode);
        SyncVisibilityAndBounds();
    }

    internal void ApplyPrefs(LumaMusicPrefs prefs)
    {
        if (_closed) return;
        _prefs = prefs;
        _lockItem.IsChecked = prefs.GlobalLocked;
    }

    internal void ApplySnapshot(MediaSnapshot snapshot)
    {
        if (_closed) return;
        bool sourceChanged = !string.Equals(_snapshot.SourceId, snapshot.SourceId, StringComparison.OrdinalIgnoreCase) ||
                             _snapshot.IsConnected != snapshot.IsConnected;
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

        _control.UpdateSongInfo(snapshot);
        UpdateCollapsedVisual(snapshot);

        if (sourceChanged)
        {
            _audioMonitor.SelectTaskbarPlayer(snapshot);
            _control.ApplyAppearanceSettings();
        }
        SyncVisibilityAndBounds();
    }

    internal void ApplyAppearance()
    {
        if (_closed) return;
        _control.ApplyAppearanceSettings();
        if (_state is { } s) ApplyChrome(s.Dark, s.CornerPct, s.HeightDip, _collapsedMode);
    }

    internal bool IsTrackPlaying()
    {
        if (_snapshot is not { IsConnected: true }) return false;
        if (_snapshot.IsPlaying) return true;
        return _lastPlayingTick != 0 && Environment.TickCount64 - _lastPlayingTick < PlayingGraceMs;
    }

    internal bool IsTrackActive() => IsTrackPlaying();

    private void UpdateCollapsedVisual(MediaSnapshot snapshot)
    {
        bool hasArt = snapshot is { IsConnected: true, Artwork: not null };
        _collapsedCover.Source = hasArt ? snapshot.Artwork : null;
        _collapsedCover.Visibility = hasArt ? Visibility.Visible : Visibility.Collapsed;
        _collapsedNoteGlyph.Visibility = hasArt ? Visibility.Collapsed : Visibility.Visible;
    }

    private void ApplyChrome(bool dark, double cornerPct, double heightDip, bool collapsed)
    {
        double radius = collapsed
            ? heightDip * 0.5
            : Math.Min(heightDip * 0.5, 24.0) * Math.Clamp(cornerPct, 0, 100) / 100.0;
        _shell.CornerRadius = new CornerRadius(radius);
        _shell.Background = new SolidColorBrush(dark ? Color.FromArgb(0xB8, 0x16, 0x19, 0x22) : Color.FromArgb(0xCE, 0xF5, 0xF7, 0xFC));
        _shell.BorderBrush = new SolidColorBrush(dark ? Color.FromArgb(0x2E, 0xFF, 0xFF, 0xFF) : Color.FromArgb(0x28, 0x14, 0x1C, 0x2C));
        _collapsedNoteGlyph.Fill = new SolidColorBrush(dark ? Color.FromArgb(0xE0, 0xE6, 0xEC, 0xF8) : Color.FromArgb(0xE0, 0x1E, 0x29, 0x3B));
        _collapsedHoverOverlay.CornerRadius = new CornerRadius(heightDip * 0.5);
        double artSize = Math.Max(20.0, heightDip - 6.0);
        _collapsedCoverHost.Width = artSize;
        _collapsedCoverHost.Height = artSize;
        _collapsedCoverHost.CornerRadius = new CornerRadius(artSize * 0.5);
        _collapsedCoverClip.Center = new Point(artSize * 0.5, artSize * 0.5);
        _collapsedCoverClip.RadiusX = artSize * 0.5;
        _collapsedCoverClip.RadiusY = artSize * 0.5;
    }

    private void SyncVisibilityAndBounds()
    {
        if (_closed) return;
        if (_state is not { } s || !_snapshot.IsConnected)
        {
            SetActive(false, collapsed: false);
            return;
        }

        bool collapsed = !IsTrackPlaying();
        double heightDip = Math.Max(28.0, s.HeightDip);
        double availDip = Math.Max(0, s.SlotRightDip - s.SlotLeftDip);
        double monWidthDip = s.MonW / s.Scale;

        bool canFit = _savedDockPos is not null
            ? monWidthDip >= (collapsed ? heightDip + EdgeMarginDip * 2 : MinExpandedWidthDip + EdgeMarginDip * 2)
            : availDip >= (collapsed ? heightDip : 120.0);
        bool show = s.DockVisible && !s.Fullscreen && canFit;
        if (!show)
        {
            SetActive(false, collapsed);
            return;
        }

        double widthDip = collapsed
            ? heightDip
            : _savedDockPos is not null
                ? Math.Min(FixedExpandedWidthDip, Math.Max(MinExpandedWidthDip, monWidthDip - EdgeMarginDip * 2))
                : Math.Clamp(FixedExpandedWidthDip, 120.0, Math.Max(120.0, availDip));

        _currentWidthDip = widthDip;
        ApplyChrome(s.Dark, s.CornerPct, heightDip, collapsed);

        _control.Visibility = collapsed ? Visibility.Collapsed : Visibility.Visible;
        _collapsedButton.Visibility = collapsed ? Visibility.Visible : Visibility.Collapsed;
        if (!collapsed && Math.Abs(_appliedControlWidthDip - widthDip) > 0.5)
        {
            _appliedControlWidthDip = widthDip;
            _control.ApplyPrimaryLength(widthDip);
        }

        if (Math.Abs(Width - widthDip) > 0.5) Width = widthDip;
        if (Math.Abs(Height - heightDip) > 0.5) Height = heightDip;

        if (!_dragging)
        {
            double leftDip = _savedDockPos is { } saved
                ? Math.Clamp(saved.CenterRatio * monWidthDip - widthDip * 0.5, EdgeMarginDip, Math.Max(EdgeMarginDip, monWidthDip - widthDip - EdgeMarginDip))
                : s.SlotLeftDip;
            int x = (int)Math.Round(s.MonX + leftDip * s.Scale);
            int y = (int)Math.Round(s.MonY + (s.BottomDip - heightDip) * s.Scale);
            int w = Math.Max(1, (int)Math.Round(widthDip * s.Scale));
            int h = Math.Max(1, (int)Math.Round(heightDip * s.Scale));
            if (!IsVisible) Show();
            if (_hwnd != 0 && (x != _lastPlacedX || y != _lastPlacedY || w != _lastPlacedW || h != _lastPlacedH))
            {
                _lastPlacedX = x;
                _lastPlacedY = y;
                _lastPlacedW = w;
                _lastPlacedH = h;
                SetWindowPos(_hwnd, 0, x, y, w, h, SwpNoZOrder | SwpNoActivate);
            }
        }

        SetActive(true, collapsed);
    }

    private void SetActive(bool active, bool collapsed)
    {
        bool shouldStreamControl = active && !collapsed;
        bool shouldSpectrum = shouldStreamControl && _snapshot.IsPlaying && !_dragging && _control.IsSpectrumPresented;

        if (active == _surfaceActive && collapsed == _collapsedMode)
        {
            if (shouldSpectrum && !_spectrumTimer.IsEnabled) _spectrumTimer.Start();
            else if (!shouldSpectrum && _spectrumTimer.IsEnabled) _spectrumTimer.Stop();
            return;
        }

        _surfaceActive = active;
        _collapsedMode = collapsed;

        if (active)
        {
            if (!IsVisible) Show();
            if (shouldStreamControl)
            {
                _control.ApplyBackgroundPruneLevel(MemoryPruneLevel.None);
                SetCollapsedHover(false);
                if (shouldSpectrum) _spectrumTimer.Start();
                else _spectrumTimer.Stop();
            }
            else
            {
                _spectrumTimer.Stop();
                _control.ApplyBackgroundPruneLevel(MemoryPruneLevel.DisplayOff);
            }
        }
        else
        {
            _pressPending = false;
            EndDrag(commit: false);
            _spectrumTimer.Stop();
            SetCollapsedHover(false);
            _lastPlacedX = int.MinValue;
            _control.ApplyBackgroundPruneLevel(MemoryPruneLevel.DisplayOff);
            if (IsVisible) Hide();
        }
    }

    private void SetCollapsedHover(bool hover)
    {
        double target = hover && _collapsedMode && !_dragging ? 1.0 : 0.0;
        _collapsedHoverOverlay.BeginAnimation(OpacityProperty, new DoubleAnimation(target, TimeSpan.FromMilliseconds(140)));
    }

    private void OnShellPreviewMouseDown(object sender, MouseButtonEventArgs e)
    {
        if (e.ChangedButton != MouseButton.Left || _hwnd == 0) return;
        if (!_collapsedMode && IsInsideProgressRail(e.OriginalSource as DependencyObject))
            return;
        if (!GetCursorPos(out _dragStartCursor) || !GetWindowRect(_hwnd, out var r))
            return;
        _dragStartWin = new POINT { X = r.Left, Y = r.Top };
        _pressPending = true;
        _dragging = false;
    }

    private void OnShellPreviewMouseMove(object sender, MouseEventArgs e)
    {
        if (_state is not { } s || _hwnd == 0) return;
        if (!_pressPending && !_dragging) return;
        if (e.LeftButton != MouseButtonState.Pressed)
        {
            _pressPending = false;
            EndDrag(commit: _dragging);
            return;
        }
        if (!GetCursorPos(out var cur)) return;

        double scale = s.Scale;
        if (!_dragging)
        {
            int threshold = Math.Max(5, (int)Math.Round(5.0 * scale));
            if (Math.Abs(cur.X - _dragStartCursor.X) < threshold)
                return;

            _dragging = true;
            _suppressControlClickUntil = Environment.TickCount64 + 350;
            _control.SuppressNextSurfaceClick();
            _spectrumTimer.Stop();
            SetCollapsedHover(false);

            int wPx = Math.Max(1, (int)Math.Round(_currentWidthDip * scale));
            _dragMinX = s.MonX + (int)Math.Round(EdgeMarginDip * scale);
            _dragMaxX = Math.Max(_dragMinX, s.MonX + s.MonW - wPx - (int)Math.Round(EdgeMarginDip * scale));
            _dragY = (int)Math.Round(s.MonY + (s.BottomDip - Math.Max(28.0, s.HeightDip)) * scale);
            _lastAppliedDragX = _dragStartWin.X;
            _pendingDragX = _dragStartWin.X;
            _hasPendingDragX = false;

            _shell.CaptureMouse();
            if (!_renderingHooked)
            {
                _renderingHooked = true;
                CompositionTarget.Rendering += OnDragRenderFrame;
            }
            e.Handled = true;
        }

        _pendingDragX = Math.Clamp(_dragStartWin.X + (cur.X - _dragStartCursor.X), _dragMinX, _dragMaxX);
        _hasPendingDragX = true;
        e.Handled = true;
    }

    private void OnDragRenderFrame(object? sender, EventArgs e)
    {
        if (!_dragging || _hwnd == 0 || !_hasPendingDragX) return;
        _hasPendingDragX = false;
        if (_pendingDragX == _lastAppliedDragX) return;
        _lastAppliedDragX = _pendingDragX;
        SetWindowPos(_hwnd, 0, _pendingDragX, _dragY, 0, 0, SwpNoSize | SwpNoZOrder | SwpNoActivate | SwpNoSendChanging);
    }

    private void OnShellPreviewMouseUp(object sender, MouseButtonEventArgs e)
    {
        if (e.ChangedButton != MouseButton.Left) return;
        bool wasDragging = _dragging;
        bool wasPending = _pressPending;
        _pressPending = false;

        if (wasDragging)
        {
            _suppressControlClickUntil = Environment.TickCount64 + 350;
            EndDrag(commit: true);
            e.Handled = true;
            return;
        }

        if (wasPending && _collapsedMode)
        {
            e.Handled = true;
            _ = ResumePlaybackAsync();
        }
    }

    private void EndDrag(bool commit)
    {
        if (!_dragging) return;
        _dragging = false;

        if (_renderingHooked)
        {
            _renderingHooked = false;
            CompositionTarget.Rendering -= OnDragRenderFrame;
        }

        if (commit && _hasPendingDragX && _hwnd != 0 && _pendingDragX != _lastAppliedDragX)
        {
            _lastAppliedDragX = _pendingDragX;
            SetWindowPos(_hwnd, 0, _pendingDragX, _dragY, 0, 0, SwpNoSize | SwpNoZOrder | SwpNoActivate | SwpNoSendChanging);
        }
        _hasPendingDragX = false;

        if (_shell.IsMouseCaptured) _shell.ReleaseMouseCapture();
        _lastPlacedX = int.MinValue;

        if (commit && _hwnd != 0 && _state is { } s && GetWindowRect(_hwnd, out var r))
        {
            double scale = s.Scale;
            double monWidthDip = Math.Max(1.0, s.MonW / scale);
            double leftDip = (r.Left - s.MonX) / scale;
            double centerRatio = Math.Clamp((leftDip + _currentWidthDip * 0.5) / monWidthDip, 0.0, 1.0);
            _savedDockPos = new LumaDockMusicPosition(centerRatio);
            LumaHostBridge.SaveDockMusicPosition(_savedDockPos);
        }

        if (_surfaceActive && !_collapsedMode && _snapshot.IsPlaying && _control.IsSpectrumPresented && !_spectrumTimer.IsEnabled)
            _spectrumTimer.Start();
    }

    private static bool IsInsideProgressRail(DependencyObject? source)
    {
        var cur = source;
        while (cur is not null)
        {
            if (cur is FrameworkElement fe && string.Equals(fe.Name, "TaskbarRestProgressHitRail", StringComparison.Ordinal))
                return true;
            cur = cur is Visual or System.Windows.Media.Media3D.Visual3D
                ? VisualTreeHelper.GetParent(cur)
                : cur is ContentElement ce
                    ? ContentOperations.GetParent(ce) ?? LogicalTreeHelper.GetParent(cur)
                    : LogicalTreeHelper.GetParent(cur);
        }
        return false;
    }

    private async Task ResumePlaybackAsync()
    {
        if (_closed || !_snapshot.IsConnected) return;
        bool ok = false;
        if (!string.IsNullOrEmpty(_snapshot.SourceId))
        {
            try { ok = await _viewModel.SetPlaybackAsync(_snapshot.SourceId, true); }
            catch { ok = false; }
        }
        if (!ok && !_closed)
            Execute(_viewModel.TogglePlayPauseCommand);
    }

    private void OnCollapsedWheel(object sender, MouseWheelEventArgs e)
    {
        if (_closed) return;
        bool shift = Keyboard.Modifiers.HasFlag(ModifierKeys.Shift);
        bool left = e.LeftButton == MouseButtonState.Pressed;
        bool right = e.RightButton == MouseButtonState.Pressed;
        _ = HandleWheelCoreAsync(e.Delta, shift, left, right);
        e.Handled = true;
    }

    private void OnWheelRequested(object? sender, PlayerSurfaceWheelEventArgs wheel)
    {
        if (_closed) return;
        _ = HandleWheelCoreAsync(wheel.Delta, wheel.IsShiftDown, wheel.IsLeftButtonDown, wheel.IsRightButtonDown);
    }

    private async Task HandleWheelCoreAsync(int delta, bool shift, bool left, bool right)
    {
        var result = await _interactionRouter.ExecuteWheelAsync(delta, shift, left, right);
        if (!_closed && !_collapsedMode && result is { } feedback)
            _control.SetWheelResult(feedback);
    }

    private void OnSpectrumTick(object? sender, EventArgs e)
    {
        if (_closed || !_surfaceActive || _collapsedMode || _dragging || !_snapshot.IsPlaying || !_control.IsSpectrumPresented)
        {
            _spectrumTimer.Stop();
            return;
        }
        int count = _control.EffectiveSpectrumBandCount;
        if (count > 0 && count <= _spectrumBands.Length)
        {
            _audioMonitor.GetSpectrum(_spectrumBands, count);
            _control.ApplySpectrum(_spectrumBands.AsSpan(0, count));
        }
    }

    private void RaiseOpenPanel() => OpenPanelRequested?.Invoke(GetAnchorPhysicalRect());

    private static void Execute(ICommand command)
    {
        if (command.CanExecute(null))
            command.Execute(null);
    }

    protected override void OnClosed(EventArgs e)
    {
        _closed = true;
        if (_renderingHooked)
        {
            _renderingHooked = false;
            CompositionTarget.Rendering -= OnDragRenderFrame;
        }
        _spectrumTimer.Stop();
        _graceTimer.Stop();
        _control.WheelRequested -= OnWheelRequested;
        _shell.PreviewMouseLeftButtonDown -= OnShellPreviewMouseDown;
        _shell.PreviewMouseMove -= OnShellPreviewMouseMove;
        _shell.PreviewMouseLeftButtonUp -= OnShellPreviewMouseUp;
        base.OnClosed(e);
    }
}
