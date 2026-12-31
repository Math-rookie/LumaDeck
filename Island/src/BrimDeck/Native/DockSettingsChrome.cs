using System.Numerics;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using Windows.System;
using Windows.UI.Composition;
using Windows.UI.Composition.Desktop;
using WinRT;

namespace BrimDeck.Native;

// The settings HWND carries the controls and per-pixel alpha. System acrylic
// would fill its transparent corners, so only the blur is hosted below it.
internal sealed class DockSettingsChrome
{
    private readonly Window _window;
    private nint _front, _back;
    private Compositor? _compositor;
    private DesktopWindowTarget? _target;
    private SpriteVisual? _blur;
    private CompositionRoundedRectangleGeometry? _shape;
    private double _radius, _scale = 1;
    private bool _active, _failed;
    private static DispatcherQueueController? _queue;

    internal DockSettingsChrome(Window window)
    {
        _window = window;
        window.WindowStyle = WindowStyle.None;
        window.ResizeMode = ResizeMode.NoResize;
        window.AllowsTransparency = true;
        window.Background = Brushes.Transparent;
        window.MouseLeftButtonDown += DragTitle;
        window.SourceInitialized += (_, _) =>
        {
            _front = new WindowInteropHelper(window).Handle;
            HwndSource.FromHwnd(_front)?.AddHook(WindowMessage);
            // No frame extension, non-client border, native corner preset or shadow.
            if (OperatingSystem.IsWindowsVersionAtLeast(10, 0, 22000))
            {
                SetAttribute(_front, 33, 1);
                SetAttribute(_front, 34, -2);
            }
        };
        window.IsVisibleChanged += (_, _) => Sync();
        window.Closed += (_, _) => ReleaseGlass();
    }

    private void DragTitle(object sender, MouseButtonEventArgs e)
    {
        // Buttons consume their own presses. Empty title space moves the popup.
        if (!e.Handled && e.LeftButton == MouseButtonState.Pressed &&
            e.GetPosition(_window).Y < 54 * _scale)
        {
            e.Handled = true;
            _window.DragMove();
        }
    }

    internal bool Update(bool live, double radius, double scale)
    {
        _radius = radius;
        _scale = scale;
        if (_front == 0) return false;
        _active = false;
        if (live && !_failed && !SystemParameters.HighContrast && OperatingSystem.IsWindowsVersionAtLeast(10, 0, 22000))
        {
            try
            {
                if (_back == 0) CreateGlass();
                _active = true;
            }
            catch (Exception e) when (e is COMException or InvalidCastException or ArgumentException or
                InvalidOperationException or NotSupportedException or TypeLoadException or UnauthorizedAccessException)
            {
                _failed = true;
                ReleaseGlass();
            }
        }
        Sync();
        TextClarity.SetClearType(_window, !_active);
        TextOptions.SetTextRenderingMode(_window, _active ? TextRenderingMode.Grayscale : TextRenderingMode.Auto);
        return _active;
    }

    private void CreateGlass()
    {
        // Keep a single dispatcher queue on the WPF thread across window reopens.
        if (DispatcherQueue.GetForCurrentThread() is null && _queue is null)
        {
            Marshal.ThrowExceptionForHR(CreateDispatcherQueueController(new QueueOptions(12, 2, 2), out var raw));
            try { _queue = MarshalInspectable<DispatcherQueueController>.FromAbi(raw); }
            finally { Marshal.Release(raw); }
        }

        const uint Tool = 0x80, PassThrough = 0x20, NoActivate = 0x08000000, NoBitmap = 0x00200000, Layered = 0x80000;
        const uint Popup = 0x80000000;
        _back = CreateWindowExW(Tool | PassThrough | NoActivate | NoBitmap | Layered, "Static", "",
            Popup, 0, 0, 1, 1, 0, 0, 0, 0);
        if (_back == 0 || !SetLayeredWindowAttributes(_back, 0, 255, 2) || !SetAttribute(_back, 17, 1))
            throw new InvalidOperationException("Windows host backdrop unavailable.");
        SetAttribute(_back, 33, 1);
        SetAttribute(_back, 34, -2);

        var c = _compositor = new Compositor();
        var interop = c.As<ICompositorDesktopInterop>();
        interop.CreateDesktopWindowTarget(_back, false, out var result);
        try { _target = MarshalInspectable<DesktopWindowTarget>.FromAbi(result); }
        finally { Marshal.Release(result); }
        _shape = c.CreateRoundedRectangleGeometry();
        _blur = c.CreateSpriteVisual();
        _blur.Clip = c.CreateGeometricClip(_shape);
        _blur.Brush = c.CreateHostBackdropBrush();
        _target.Root = _blur;
    }

    private nint WindowMessage(nint hwnd, int message, nint wparam, nint lparam, ref bool handled)
    {
        // Follow position, size, visibility and stacking without polling.
        if (message == 0x0047) Sync(); // WM_WINDOWPOSCHANGED
        else if (message == 0x0002) ReleaseGlass(); // WM_DESTROY
        return 0;
    }

    private void Sync()
    {
        if (_back == 0 || _front == 0) return;
        if (!_active || !_window.IsVisible || !IsWindowVisible(_front) || IsIconic(_front) ||
            !GetWindowRect(_front, out var bounds))
        {
            ShowWindow(_back, 0);
            return;
        }
        int w = bounds.Right - bounds.Left, h = bounds.Bottom - bounds.Top;
        if (w < 1 || h < 1) return;
        try
        {
            var size = new Vector2(w, h);
            var r = new Vector2((float)(_radius * VisualTreeHelper.GetDpi(_window).DpiScaleX));
            if (_shape!.Size != size) _shape.Size = _blur!.Size = size;
            if (_shape.CornerRadius != r) _shape.CornerRadius = r;
            // Put the glass immediately behind this window, never globally on top.
            const uint NoActivate = 0x10, Show = 0x40, NoOwnerOrder = 0x200;
            if (!SetWindowPos(_back, _front, bounds.Left, bounds.Top, w, h, NoActivate | Show | NoOwnerOrder))
                ReleaseGlass();
        }
        catch (COMException) { ReleaseGlass(); }
    }

    private void ReleaseGlass()
    {
        _active = false;
        var back = _back;
        _back = 0;
        if (back == 0) return;
        try
        {
            _target?.Dispose();
            _blur?.Dispose();
            _shape?.Dispose();
            _compositor?.Dispose();
        }
        catch (COMException) { }
        finally
        {
            DestroyWindow(back);
            _target = null;
            _blur = null;
            _shape = null;
            _compositor = null;
        }
    }

    [ComImport, Guid("29E691FA-4567-4DCA-B319-D0F207EB6807"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface ICompositorDesktopInterop
    {
        void CreateDesktopWindowTarget(nint hwnd, [MarshalAs(UnmanagedType.Bool)] bool topmost, out nint target);
    }

    [StructLayout(LayoutKind.Sequential)]
    private readonly record struct QueueOptions(int Size, int Thread, int Apartment);
    [StructLayout(LayoutKind.Sequential)]
    private struct Bounds { public int Left, Top, Right, Bottom; }

    private static bool SetAttribute(nint hwnd, int id, int value) => DwmSetWindowAttribute(hwnd, id, ref value, 4) >= 0;
    [DllImport("dwmapi")] private static extern int DwmSetWindowAttribute(nint hwnd, int attr, ref int value, int size);
    [DllImport("CoreMessaging")] private static extern int CreateDispatcherQueueController(QueueOptions options, out nint controller);
    [DllImport("user32", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern nint CreateWindowExW(uint flags, string cls, string title, uint style, int x, int y, int width,
        int height, nint owner, nint menu, nint instance, nint args);
    [DllImport("user32")] private static extern bool GetWindowRect(nint hwnd, out Bounds bounds);
    [DllImport("user32")] private static extern bool IsIconic(nint hwnd);
    [DllImport("user32")] private static extern bool IsWindowVisible(nint hwnd);
    [DllImport("user32")] private static extern bool ShowWindow(nint hwnd, int action);
    [DllImport("user32")] private static extern bool SetLayeredWindowAttributes(nint hwnd, uint key, byte alpha, uint flags);
    [DllImport("user32")] private static extern bool SetWindowPos(nint hwnd, nint after, int x, int y, int w, int h, uint flags);
    [DllImport("user32")] private static extern bool DestroyWindow(nint hwnd);
}
