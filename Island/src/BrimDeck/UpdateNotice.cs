using BrimDeck.Core;
using BrimDeck.Native;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Threading;

namespace BrimDeck;

public partial class MainWindow
{
    // Fallback when smart immersion is off and the Dock does not send a fullscreen state.
    internal bool FullscreenForNotices => _context is ScreenContext.Exclusive or ScreenContext.Borderless;
}

// A passive reminder. Only the settings dialog can give the installer permission to run.
internal sealed class UpdateNotice : Window
{
    private readonly DispatcherTimer _timer = new(DispatcherPriority.Background);
    private readonly App _app;
    private readonly UpdateManager _updates;
    private readonly string _version;
    private long _expires;
    private static UpdateNotice? _pending;

    internal static void ShowReady(UpdateManager manager)
    {
        if (Application.Current is not App { Exiting: false } app) return;
        if (!app.Dispatcher.CheckAccess())
        {
            if (!app.Dispatcher.HasShutdownStarted) app.Dispatcher.InvokeAsync(() => ShowReady(manager));
            return;
        }
        if (!manager.AutoCheck || !manager.AutoDownload || !manager.Ready || manager.NewVersion is not { } version) return;
        if (_pending?._version == version) return;
        _pending?.Close();
        _pending = new UpdateNotice(app, manager, version);
        _pending.Review();
    }

    private UpdateNotice(App app, UpdateManager updates, string version)
    {
        _app = app;
        _updates = updates;
        _version = version;
        Title = $"LumaDeck v{version} 已就绪";
        Width = 358;
        Height = 50;
        WindowStyle = WindowStyle.None;
        AllowsTransparency = true;
        Background = Brushes.Transparent;
        ResizeMode = ResizeMode.NoResize;
        ShowInTaskbar = false;
        ShowActivated = false;
        Topmost = true;
        SourceInitialized += (_, _) => WindowsHost.ConfigureOverlay(this, capturable: false);
        Resources.MergedDictionaries.Add(new ResourceDictionary
        {
            Source = new Uri("/LumaIsland;component/SettingsResources.xaml", UriKind.Relative)
        });
        new SettingsPalette(true).Apply(Resources);
        var panel = new DockPanel();
        var install = Choice("立即更新", "update_notice_install", "SettingsPrimaryButton");
        install.Click += async (_, _) =>
        {
            Close();
            if (!Valid || _updates.Busy) return;
            _app.OpenLumaSettings();
            if (_app.Windows.OfType<SettingsWindow>().FirstOrDefault() is { } settings)
                await settings.ConfirmUpdateAsync(_updates);
        };
        var later = Choice("稍后提醒", "update_notice_later", "SettingsButton");
        later.Margin = new Thickness(0, 0, 4, 0);
        later.ToolTip = "4 小时后再次提醒";
        later.Click += (_, _) =>
        {
            Hide();
            Schedule(TimeSpan.FromHours(4));
        };
        foreach (var button in new[] { install, later })
        {
            DockPanel.SetDock(button, Dock.Right);
            panel.Children.Add(button);
        }
        var mark = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center,
            Margin = new Thickness(0, 0, 8, 0) };
        foreach (var height in new[] { 12, 20, 15 })
            mark.Children.Add(new Border { Width = 4, Height = height, Background = UI.Brush("#6CDAD8"),
                CornerRadius = new CornerRadius(2), Margin = new Thickness(1, 0, 1, 0) });
        panel.Children.Add(mark);
        panel.Children.Add(UI.Centered(Title, 13, "#F3F5FA", FontWeights.SemiBold));
        Content = new Border
        {
            CornerRadius = new CornerRadius(25), BorderThickness = new Thickness(.5),
            BorderBrush = UI.Brush("#42FFFFFF"), Background = UI.Brush("#F322242A"),
            Padding = new Thickness(16, 0, 12, 0), Child = panel
        };
        _timer.Tick += (_, _) => Review();
        _updates.Changed += CancelIfStale;
        Closed += (_, _) =>
        {
            _timer.Stop();
            _updates.Changed -= CancelIfStale;
            _pending = null;
        };
    }

    private Button Choice(string text, string id, string style)
    {
        var button = new Button { Content = text, Style = (Style)FindResource(style),
            Focusable = false, VerticalAlignment = VerticalAlignment.Center };
        AutomationProperties.SetAutomationId(button, id);
        return button;
    }

    private bool Valid => !_app.Exiting && _updates.AutoCheck && _updates.AutoDownload &&
        _updates.Ready && _updates.NewVersion == _version;

    private void CancelIfStale()
    {
        if (!Dispatcher.CheckAccess()) Dispatcher.InvokeAsync(CancelIfStale);
        else if (_pending == this && !Valid) Close();
    }

    private void Schedule(TimeSpan delay)
    {
        _timer.Stop();
        _timer.Interval = delay;
        _timer.Start();
    }

    [DllImport("shell32.dll")]
    private static extern int SHQueryUserNotificationState(out int state);

    private void Review()
    {
        if (!Valid) { Close(); return; }
        const int acceptsNotifications = 5;
        if (_updates.Busy || DisplayPower.Unseen || _app.Immersion.Forced == WindowBehavior.Hide ||
            (_app.Immersion.Forced is null && _app.Deck.FullscreenForNotices) ||
            (SHQueryUserNotificationState(out int state) == 0 && state != acceptsNotifications))
        {
            if (IsVisible) Hide();
            Schedule(TimeSpan.FromSeconds(3));
            return;
        }
        if (!IsVisible)
        {
            var (_, work, scale) = WindowsHost.PrimaryScreen();
            Left = work.Right / scale - Width - 12;
            Top = work.Bottom / scale - Height - 68;
            _expires = Environment.TickCount64 + 12000;
            Show();
            Schedule(TimeSpan.FromMilliseconds(300));
        }
        else if (!IsMouseOver && Environment.TickCount64 >= _expires) Close();
    }
}
