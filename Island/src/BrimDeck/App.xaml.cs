// BrimDeck Lite | adapted from BrimDeck v1.4.4 for personal use.
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading.Channels;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using BrimDeck.Core;
using BrimDeck.Native;

namespace BrimDeck;

internal enum DeckRefresh { All, None }

public partial class App : Application
{
    public App()
    {
        PixelClip.Register();
        InputInk.Register();
    }

    private Mutex? _mutex;
    internal Core.RenderAdapters RenderAdapters { get; private set; } = Core.RenderAdapters.Unknown;
    private EventWaitHandle? _settingsEvent = null;
    private RegisteredWaitHandle? _listener = null;
    private TrayIcon? _tray = null;
    private SettingsWindow? _settingsWindow;
    internal UpdateManager? Updates { get; private set; }
    private readonly DispatcherTimer _save = new() { Interval = TimeSpan.FromMilliseconds(400) };
    public DeckSettings Settings { get; private set; } = new();
    public SettingsStore Store { get; private set; } = null!;
    public UsageService Usage { get; private set; } = null!;
    // The readings of the previous run, shown at the start until each source's own reading of this run arrives (UsageLastSeen). The list
    // is emptied once the first round has ended.
    internal UsageLastSeen LastSeen { get; private set; } = null!;
    internal IReadOnlyList<ProviderSnapshot> RestoredUsage { get; set; } = [];
    private Pricing? _prices;
    public Pricing Prices => _prices ??= new Pricing(DataHome.Root);
    public MainWindow Deck { get; private set; } = null!;
    private readonly Dictionary<string, MainWindow> _otherDecks = [];
    public IEnumerable<MainWindow> Decks => _otherDecks.Values.Prepend(Deck);
    public IReadOnlyList<DisplayInfo> Displays { get; private set; } = [];
    private bool _arrangePending;
    internal SystemSampler? Monitor { get; private set; }
    internal event Action<MonitorSnapshot>? MonitorUpdated;
    private readonly HashSet<MainWindow> _presentingMonitor = [], _stripMonitor = [];
    // The panels whose open monitor page shows the power line (PresentMonitor): the power is read for those, and for a row that chose it.
    private readonly HashSet<MainWindow> _presentingPower = [];
    private readonly HashSet<MainWindow> _heldStrip = [];
    public CancellationTokenSource Lifetime { get; } = new();
    public bool Exiting { get; private set; }

    // Tooltip delays are not inherited, so the defaults are replaced for every element before any window exists.
    // The system hover time on some machines is a full second; every tooltip here opens after the same short pause.
    static App()
    {
        System.Windows.Controls.ToolTipService.InitialShowDelayProperty.OverrideMetadata(typeof(FrameworkElement), new FrameworkPropertyMetadata(120));
        System.Windows.Controls.ToolTipService.BetweenShowDelayProperty.OverrideMetadata(typeof(FrameworkElement), new FrameworkPropertyMetadata(400));
        System.Windows.Controls.ToolTipService.ShowDurationProperty.OverrideMetadata(typeof(FrameworkElement), new FrameworkPropertyMetadata(20000));
    }

    // The element whose tooltip opens next (OnStartup).
    private WeakReference<DependencyObject>? _toolTipOwner;
    protected override void OnStartup(StartupEventArgs e)
    {
        base.OnStartup(e);
        // Menus and tooltips take the text rendering of what they open from as they open (PanelTheme.Text). A tooltip opened by
        // the service has no placement target, so its owner is noted as the service raises ToolTipOpening on it.
        EventManager.RegisterClassHandler(typeof(FrameworkElement), FrameworkElement.ToolTipOpeningEvent,
            new System.Windows.Controls.ToolTipEventHandler((_, args) => _toolTipOwner = new WeakReference<DependencyObject>((DependencyObject)args.OriginalSource)), true);
        EventManager.RegisterClassHandler(typeof(System.Windows.Controls.ToolTip), System.Windows.Controls.ToolTip.OpenedEvent, new RoutedEventHandler((sender, _) =>
        {
            var tip = (System.Windows.Controls.ToolTip)sender;
            PanelTheme.Text(tip, tip.PlacementTarget ?? (_toolTipOwner?.TryGetTarget(out var owner) == true ? owner : null));
        }));
        ToolTipBounds.Install();
        EventManager.RegisterClassHandler(typeof(System.Windows.Controls.ContextMenu), System.Windows.Controls.ContextMenu.OpenedEvent,
            new RoutedEventHandler((sender, _) => PanelTheme.Text((System.Windows.Controls.ContextMenu)sender, ((System.Windows.Controls.ContextMenu)sender).PlacementTarget)));
        Resources[SystemParameters.VerticalScrollBarWidthKey] = 7.0;
        bool indicatorPipe = e.Args.Length == 5 && e.Args[4] == "--indicator-pipe";
        bool settingsPipe = e.Args.Length == 5 && e.Args[4] is "--deck" or "--deck-hidden";
        if ((e.Args.Length != 4 && !indicatorPipe && !settingsPipe) || e.Args[0] != "--parent" || !int.TryParse(e.Args[1], out int pid)
            || !int.TryParse(e.Args[2], out _gap) || _gap is < 0 or > 16 || e.Args[3] is not ("0" or "1"))
        { Shutdown(); return; }
        UsageEnabled = e.Args[3] == "1";
        UserHidden = settingsPipe && e.Args[4] == "--deck-hidden";
        try
        {
            _parent = System.Diagnostics.Process.GetProcessById(pid);
            string path = Path.GetFullPath(Path.Combine(AppContext.BaseDirectory,"..","LumaDeck.exe"));
            if (!string.Equals(_parent.MainModule?.FileName,path,StringComparison.OrdinalIgnoreCase) || _parent.HasExited) { Shutdown(); return; }
        }
        catch { Shutdown();return; }
        _mutex = new Mutex(true, @"Local\LumaDeck.Island." + pid, out var first);
        if(!first){Shutdown();return;}
        SetCurrentProcessExplicitAppUserModelID("LumaDeck.Island");
        Directory.CreateDirectory(DataHome.Root);
        RecordCrashes();
        var folder = DataHome.Root;
        if (!LoadSettings(folder)) { Shutdown(); return; }
        if(Store.IsFirstStart)
        {
            Settings.Style = CompactStyle.Line;
            Settings.LineLength=56; Settings.LineThickness=4; Settings.LineTop=0;
            Settings.Width=520; Settings.Height=200; Settings.AnimationDuration=360;
            Settings.PanelTheme="dark"; Settings.DefaultPage=DefaultDeckPage.Last;
            Settings.LastPage=DeckPage.Monitor;
            Settings.MonitorPalette=(MonitorPalette)3;
        }
        bool reposition = Settings.LineTop != _gap || Settings.CapsuleTop != _gap;
        Restrict(Settings);
        Native.Direct3D9Block.Install();
            RenderAdapters = Core.RenderAdapters.SharedMemory;
        SensorGuard.Start(folder);
        UseLanguage(); UseFont(); UseTimeZone();
        PanelTheme.Use(Settings);
        if (Store.MigratedUsage || reposition || Store.IsFirstStart || Store.MigratedStyle || Settings.AppVersion != ApplicationVersion.Current) FlushSettings();
        // Keep the first dashboard ready for existing users. A monitor-only session
        // does not need the price catalog, its model indices or an HTTP client.
        if (UsageEnabled) _ = Prices;
        Usage = new UsageService(new DesktopSources());
        LastSeen = new UsageLastSeen(Path.Combine(folder, UsageLastSeen.FileName));
        RowFrames.Use(MemoryPlan);
        Deck = new MainWindow(this); MainWindow = Deck;
        FramePump.Install(Dispatcher); FramePump.Use();
        Displays = Native.Displays.Current(); AssignDisplays();
#if LITE_CHECK
        Deck.ShowActivated=false;
        Deck.Opacity = 0;
        Deck.IsHitTestVisible = false;
#endif
        Deck.ShowActivated=false;
        Deck.Show();
        Step(() =>
        {
            DisplayPower.Install(Dispatcher);
            DisplayPower.Changed += UpdateMonitorSettingsDemand;
            DisplayPower.Changed += UpdateDisplayPowerForDecks;
        });
        _save.Tick += (_, _) => FlushSettings();

        _ = WatchOwner();
        if (indicatorPipe && Console.IsOutputRedirected) StartIndicatorPipe();
        if (settingsPipe)
        {
            StartSettingsPipe();
            Updates = UpdateManager.ForInstalledCopy(UpdateNotice.ShowReady);
            if (Updates != null) _ = Updates.StartAsync();
        }
        _ = ReadActions();
        // Many sessions never expand a panel. They still have startup-only objects.
        ScheduleIdleRelease();
    }
    private System.Diagnostics.Process? _parent;
    private int _gap;
    internal bool UsageEnabled { get; private set; }
    internal IslandImmersion Immersion { get; } = new();
    private ChannelWriter<string>? _indicators;

    // A slow or closed reader must not hold up the hover animations. While a write
    // is in flight, keep only the latest value from a length/thickness slider.
    private void StartIndicatorPipe()
    {
        var pipe = Channel.CreateBounded<string>(new BoundedChannelOptions(1)
        {
            SingleReader = true, SingleWriter = true, FullMode = BoundedChannelFullMode.DropOldest
        });
        _indicators = pipe.Writer;
        _ = Task.Run(async () =>
        {
            try
            {
                using var stream = Console.OpenStandardOutput();
                await foreach (string line in pipe.Reader.ReadAllAsync(Lifetime.Token))
                {
                    stream.Write(Encoding.ASCII.GetBytes(line));
                    stream.Flush();
                }
            }
            catch (Exception ex) when (ex is IOException or OperationCanceledException or ObjectDisposedException or UnauthorizedAccessException) { }
            finally { pipe.Writer.TryComplete(); }
        });
    }

    internal void PublishIndicator(Color color)
    {
        if (_indicators is { } writer && Immersion.Indicator(Settings, color.R, color.G, color.B) is { } line)
            writer.TryWrite(line);
    }
    private CancellationTokenSource _usageCts = new();
    internal CancellationToken UsageToken => _usageCts.Token;
    private void InvalidateUsage()
    {
        var previous = _usageCts;
        _usageCts = new();
        previous.Cancel();
        RestoredUsage = [];
        KeepUsage(LastSeen.Clear);
        foreach (var deck in Decks.ToList()) deck.ResetUsage();
    }
    private void Restrict(DeckSettings s)
    {
        s.StartupMode=StartupMode.Off;
        s.ShowTrayIcon=false;
        s.LineTop = s.CapsuleTop = _gap;
        s.LowQuotaAlerts=s.QuotaResetAlerts=s.QuotaAlerts=false;
        if (!UsageEnabled)
            foreach (var app in s.Apps) app.LiveQuota = false;
        s.UsagePage=s.MonitorPage=true;
    }
    private async Task WatchOwner()
    {
        try{await _parent!.WaitForExitAsync();}catch{}
        if (!Exiting) ExitApplication();
    }
    // The owner is the only writer. Pipe closure also cleans up the island on unexpected exit.
    private async Task ReadActions()
    {
        try {
            using var stream = Console.OpenStandardInput();
            using var lines = new StreamReader(stream);
            while(!Exiting) {
                var line=await Task.Run(()=>lines.ReadLine());
                if(line==null || line=="quit")break;
                if (line == "settings") { OpenSettingsPage(SettingsWindow.GeneralPage); continue; }
                if (line == "activate-settings")
                {
                    // A task switch must not navigate, rebuild the page, or reopen a closed window.
                    if (_settingsWindow is { IsVisible: true } existing) BringSettingsForward(existing);
                    continue;
                }
                if (line is "profile-ok" or "profile-invalid")
                {
                    _settingsWindow?.ProfileStatus(line == "profile-ok" ? "导入成功。原设置已保存在 Backups 文件夹。" : "文件不兼容或备份、保存失败，原设置已保留。");
                    continue;
                }
                if (line.StartsWith("snapshot ", StringComparison.Ordinal))
                {
                    _settingsWindow?.ApplySnapshot(line[9..]);
                    continue;
                }
                if (Immersion.Update(line))
                {
                    foreach (var deck in Decks.ToList()) deck.ApplySettings();
                    continue;
                }
                if(line=="show" && UserHidden || line=="hide" && !UserHidden)ToggleHidden();
                if (line.Split(' ') is ["preferences", var raw, var flag]
                    && int.TryParse(raw, out int gap) && gap is >= 0 and <= 16 && flag is "0" or "1")
                {
                    bool changed = UsageEnabled != (flag == "1");
                    if (!changed && _gap == gap) continue;
                    _gap = gap;
                    UsageEnabled = flag == "1";
                    Restrict(Settings);
                    if (changed) InvalidateUsage();
                    QueueSave();
                    foreach (var deck in Decks.ToList()) deck.ApplySettings();
                    if (changed && UsageEnabled) _ = Deck.RefreshAsync();
                }
            }
        }catch(IOException){}
        if(!Exiting) ExitApplication();
    }
    // Every change goes back to the owning process. No second TOML writer,
    // network request, or public window message can set a Dock preference.
    private StreamWriter? _settingsPipe;
    private void StartSettingsPipe()
    {
        _settingsPipe = new StreamWriter(Console.OpenStandardOutput(), new UTF8Encoding(false)) { AutoFlush = true };
    }

    internal void SendSetting(string command)
    {
        try { _settingsPipe?.WriteLine(command); }
        catch (IOException) { _settingsWindow?.SaveStatus("底栏连接已断开，请重新打开 LumaDeck。", true); }
    }

    internal void OpenLumaSettings() => OpenSettingsPage(SettingsWindow.GeneralPage);
    internal void Step(Action step)
    {
        try { step(); }
        catch (Exception ex) when (ex is not OutOfMemoryException) { _recordCrash?.Invoke(ex); }
    }
    private Action<object>? _recordCrash;
    private void RecordCrashes()
    {
        var log = Path.Combine(DataHome.Root, "crash.log");
        void Write(object error)
        {
            try
            {
                Directory.CreateDirectory(Path.GetDirectoryName(log)!);
                // The log keeps only recent entries.
                if (File.Exists(log) && new FileInfo(log).Length > 1_048_576) File.Delete(log);
                File.AppendAllText(log, $"[{DateTimeOffset.Now:yyyy-MM-dd HH:mm:ss zzz}] {ApplicationVersion.Current}\n{error}\n\n");
            }
            catch (Exception ex) when (ex is IOException or UnauthorizedAccessException) { }
        }
        _recordCrash = Write;
        DispatcherUnhandledException += (_, args) => { Write(args.Exception); args.Handled = !Exiting; };
        AppDomain.CurrentDomain.UnhandledException += (_, args) => Write(args.ExceptionObject);
        TaskScheduler.UnobservedTaskException += (_, args) => { Write(args.Exception); args.SetObserved(); };
    }
    private bool UseFont() { bool changed = Fonts.Use(Settings.UiFont); if (changed) PanelTheme.Outdate(); if (!_fontsPublished) { _fontsPublished = true; Fonts.Publish(Resources); } return changed; }
    private bool _fontsPublished;
    // Names used by XAML templates follow the language through these resources.
    private void UseLanguage()
    {
        Loc.Use(Settings.Language);
        Resources["PinSourceName"] = Loc.T("固定显示", "Pin");
        Resources["UnpinSourceName"] = Loc.T("取消固定", "Unpin");
    }
    public void OpenSettings() => OpenSettingsPage(SettingsWindow.IslandPage);
    private void ShowFromRelaunch()
    {
        if (Exiting) return;

        OpenSettings();
    }
    internal void OpenSettingsPage(int page)
    {
        if (_settingsWindow is null)
        {
            _settingsWindow = new SettingsWindow(this, page);
            // What the window built is garbage once it closes: given back like a panel's after it collapses.
            _settingsWindow.Closed += (_, _) =>
            {
                SendSetting("closed");
                _settingsWindow = null;
                DirectTextRenderer.ReleaseImages();
                ScheduleIdleRelease();
            };
            _settingsWindow.Show();
            if (Store.LoadWarning is { } warning) _settingsWindow.SaveStatus(warning, true);
        }
        else _settingsWindow.FocusPage(page);
        BringSettingsForward(_settingsWindow);
        var handle = new System.Windows.Interop.WindowInteropHelper(_settingsWindow).Handle;
        SendSetting($"opened {handle.ToInt64()}");
    }

    private static void BringSettingsForward(SettingsWindow window)
    {
        if (window.WindowState == WindowState.Minimized) window.WindowState = WindowState.Normal;
        // Activate alone can leave an already active dispatcher window behind another app.
        // Raise it once on the owning thread, restoring its original stacking mode immediately.
        bool pinned = window.Topmost;
        try
        {
            window.Topmost = true;
            window.Activate();
        }
        finally { window.Topmost = pinned; }
    }
    public void UpdateSettings(DeckSettings settings) => UpdateSettings(settings, DeckRefresh.All);
    internal void UpdateSettings(DeckSettings settings, DeckRefresh refresh)
    {

        bool themeChanged = settings.PanelTheme != Settings.PanelTheme || settings.Theme != Settings.Theme;
        bool syncEnabled = !Settings.UsageAutoSync && settings.UsageAutoSync;
        settings.Normalize();
        Restrict(settings);
        bool sources = settings.ShowOpenCodeQuota != Settings.ShowOpenCodeQuota ||
            !Settings.EnabledApps.Select(a => (a.Id, a.LiveQuota)).SequenceEqual(settings.EnabledApps.Select(a => (a.Id, a.LiveQuota)));
        Settings = settings;
        if (sources) InvalidateUsage();
        if (themeChanged)
        {
            PanelTheme.Use(settings);
            Dispatcher.BeginInvoke(() => _settingsWindow?.RebuildTheme());
        }
        _tray?.SetShortcut(settings.ToggleShortcut, TogglePanel);
        QueueSave();
        if (refresh != DeckRefresh.None)
        {
            foreach (var deck in Decks.ToList()) deck.ApplySettings();
            UpdateMonitorExtras();
        }
        if (sources && UsageEnabled) _ = Deck.RefreshAsync();
        else if (syncEnabled) _ = Deck.RefreshAutomaticallyAsync(queueIfBusy:true);
    }
    private static void UseTimeZone() => DeckTime.Use("");
    internal DeckSettings SettingsFor(Guid? profile) => Settings;
    internal MemoryPlan MemoryPlan => MemoryPlan.For(Settings.MemoryMode);
    internal MainWindow PreviewDeck => Deck;
    internal void AssignDisplays() => Deck.Display = Displays.FirstOrDefault(d => d.Primary) ?? Displays.FirstOrDefault();
    internal void DisplaysChanged()
    {
        if (_arrangePending) return;
        _arrangePending = true;
        Dispatcher.BeginInvoke(() => { _arrangePending = false; Displays = Native.Displays.Current(); AssignDisplays(); Deck.ApplySettings(); });
    }
    internal void PresentMonitor(MainWindow deck, bool page, bool strip, bool power = false, bool heldStrip = false, ExpandedDemand? demand = null)
    {
        if (page) { _presentingMonitor.Add(deck); _pageDemands[deck] = demand ?? EveryDemand; } else { _presentingMonitor.Remove(deck); _pageDemands.Remove(deck); }
        if (power) _presentingPower.Add(deck); else _presentingPower.Remove(deck);
        if (strip) _stripMonitor.Add(deck); else _stripMonitor.Remove(deck);
        if (strip || heldStrip) _heldStrip.Add(deck); else _heldStrip.Remove(deck);
        LingerPageExtras();
        ApplyMonitorDemand(lingered: false);
    }
    // What the open pages read (the layout of each keeps only the items the table chooses, ExpandedPlan.Demand); a page just closed keeps
    // asking for what it did while its extras linger. An empty table reads nothing.
    private const ExpandedDemand EveryDemand = (ExpandedDemand)511;
    private readonly Dictionary<MainWindow, ExpandedDemand> _pageDemands = [];
    private ExpandedDemand _lastPageDemand;
    private bool _monitorSettingsDrives;
    private bool FindDrivesForLayout => _monitorSettingsDrives && !DisplayPower.Unseen;
    internal void WatchMonitorGridDrives(bool open)
    {
        if (_monitorSettingsDrives == open) return;
        _monitorSettingsDrives = open;
        ApplyMonitorDemand(lingered: false);
    }
    private void UpdateMonitorSettingsDemand()
    {
        if (_monitorSettingsDrives) ApplyMonitorDemand(lingered: false);
    }
    private ExpandedDemand PageDemand()
    {
        if (_presentingMonitor.Count > 0)
        {
            var all = ExpandedDemand.None;
            foreach (var deck in _presentingMonitor) all |= _pageDemands.GetValueOrDefault(deck, EveryDemand);
            return all;
        }
        return _pageExtras ? _lastPageDemand : ExpandedDemand.None;
    }
    // lingered: the page's linger just ran out (LingerPageExtras), so a sampler no longer wanted stops at once instead of lingering again.
    private void ApplyMonitorDemand(bool lingered)
    {
        // Process enumeration and per-process GPU PDH only run while a monitor page is actually open.
        var pageDemand = PageDemand();
        bool listing = _presentingMonitor.Count > 0 && (pageDemand & ExpandedDemand.Processes) != 0;
        bool wanted = pageDemand != ExpandedDemand.None || _stripMonitor.Count > 0 || FindDrivesForLayout;
        if (Exiting || Monitor is null && !wanted) return;
        // The sampler reads the choice of graphics adapter on its own thread, where each part is read whole.
        Monitor ??= CreateMonitor();
        // What is read besides the usage is set before the sampler starts, so its first collection already holds it.
        UpdateMonitorExtras();
        Monitor.SetDemand(wanted, MemoryPlan.ReadingSeconds(_presentingMonitor.Count > 0), listing, immediate: lingered);
    }
    private SystemSampler CreateMonitor()
    {
        var monitor = new SystemSampler(Dispatcher, () => (Settings.MonitorGpu, Settings.MonitorGpuName));
        monitor.UsePlan(MemoryPlan);
        monitor.Updated += snapshot => MonitorUpdated?.Invoke(snapshot);
        // A choice saved under an older key is kept under the adapter's key from now on (GpuChoice.Resolve).
        monitor.GpuKeyUpgraded += (old, key) => { if (Settings.MonitorGpu == old) { Settings.MonitorGpu = key; QueueSave(); } };
        return monitor;
    }
    private void UpdateDisplayPowerForDecks()
    {
        if (Exiting) return;
        foreach (var deck in Decks.ToList()) deck.OnDisplayPowerChanged();
    }
    private DispatcherTimer? _pageLinger;
    private bool _pageExtras, _pagePower, _pageFrames, _pageProcessNetwork;
    private void LingerPageExtras()
    {
        if (_presentingMonitor.Count > 0)
        {
            _pageLinger?.Stop();
            _lastPageDemand = PageDemand();
            _pageExtras = true; _pagePower = _presentingPower.Count > 0; _pageFrames = _presentingMonitor.Any(deck => deck.PageShowsFrames);
            _pageProcessNetwork = _presentingMonitor.Any(deck => deck.PanelSettings.MonitorSort == ProcessSort.Network);
            return;
        }
        if (!_pageExtras) return;
        var plan = MemoryPlan;
        if (!plan.LingerExtras || Exiting) { _pageLinger?.Stop(); _pageExtras = false; return; }
        // The smooth mode reads on without an end while the user is here (MemoryPlan.KeepReading); away, the linger below runs out as usual.
        if (_pageLinger is null)
        {
            _pageLinger = new DispatcherTimer(DispatcherPriority.Background, Dispatcher);
            _pageLinger.Tick += (_, _) => { _pageLinger.Stop(); _pageExtras = false; ApplyMonitorDemand(lingered: true); };
        }
        if (!_pageLinger.IsEnabled) { _pageLinger.Interval = plan.ReadingsLinger; _pageLinger.Start(); }
    }
    internal void UpdateMonitorExtras()
    {
        bool page = _presentingMonitor.Count > 0 || _pageExtras;
        bool strip = _stripMonitor.Count > 0;
        // Each panel's collapsed row shows its own profile's readings; what any of them shows is read.
        var rows = _heldStrip.Select(deck => deck.PanelSettings).Distinct().ToList();
        var held = rows.Aggregate(CompactMonitorItems.None, (items, settings) => items | Core.CompactMonitor.Shown(settings.CompactReadings));
        // A row that shows its readings is among the held ones (PresentMonitor).
        var shown = strip ? _stripMonitor.Select(deck => deck.PanelSettings).Distinct().Aggregate(CompactMonitorItems.None, (items, settings) => items | Core.CompactMonitor.Shown(settings.CompactReadings)) : CompactMonitorItems.None;
        bool Heat(CompactMonitorItems item, CompactMonitorItems among) => (among & item) != 0 && rows.Any(settings => settings.CompactReadings.FirstOrDefault(reading => reading.Item == item) is { } reading
            && reading.ShowValue && CompactFigures.Shows(reading, CompactFigures.Temperature));
        bool stripDrives = (shown & CompactMonitorItems.Storage) != 0;
        // The drives' activity for a row that shows their rates or whose boxes trace their busy share.
        bool stripActivity = _stripMonitor.Any(deck => deck.PanelSettings.CompactReadings.Any(reading => reading.Item == CompactMonitorItems.Storage && reading.Visible
            && (reading.ShowValue && (CompactFigures.Shows(reading, CompactFigures.Speed) || CompactFigures.Shows(reading, CompactFigures.Activity)) || reading.Gauge == DriveGauge.Activity)));
        if (Monitor is not null) { Monitor.GpuUsage = Settings.MonitorGpuUsage; Monitor.TrafficPeriod = Settings.MonitorTrafficPeriod; }
        var pageDemand = PageDemand();
        bool Page(ExpandedDemand what) => page && (pageDemand & what) != 0;
        // The cpu, memory and network are read only when shown by an open page or by the collapsed row's chosen items.
        Monitor?.SetReads((held & (CompactMonitorItems.Columns | CompactMonitorItems.Cpu)) != 0 || Page(ExpandedDemand.Cpu),
            (held & CompactMonitorItems.Memory) != 0 || Page(ExpandedDemand.Memory),
            (held & (CompactMonitorItems.Download | CompactMonitorItems.Upload | CompactMonitorItems.DownloadTotal | CompactMonitorItems.UploadTotal)) != 0 || Page(ExpandedDemand.Network));
        Monitor?.SetExtras(Page(ExpandedDemand.Temperatures) || Heat(CompactMonitorItems.Cpu, held) || Heat(CompactMonitorItems.Gpu, held),
            Page(ExpandedDemand.Storage) || stripDrives || FindDrivesForLayout,
            Page(ExpandedDemand.Storage) && Page(ExpandedDemand.Temperatures) || Heat(CompactMonitorItems.Storage, shown),
            // The watts (the counters, NVIDIA's helper) only for a page that shows the power line or a row that chose the reading; the battery
            // alone also for the row's charge reading.
            (_presentingPower.Count > 0 || _pageExtras && _pagePower) && Page(ExpandedDemand.Power) && PowerKnownToExist || (shown & CompactMonitorItems.Power) != 0,
            (shown & CompactMonitorItems.Charge) != 0,
            // The frame rate for a row that shows it, or an open page with room for its line.
            (shown & CompactMonitorItems.Frames) != 0 || Page(ExpandedDemand.Frames) && (_presentingMonitor.Any(deck => deck.PageShowsFrames) || _pageExtras && _pageFrames),
            // The graphics adapters for the page and the row's GPU reading (the power asks for them itself); also for the process list,
            // whose rows show each app's GPU.
            Page(ExpandedDemand.Gpu) || (shown & CompactMonitorItems.Gpu) != 0 || Page(ExpandedDemand.Processes),
            // The drives' activity for the page's drives, which show it, and for a row that shows it.
            Page(ExpandedDemand.Storage) || stripActivity,
            // Per-process network speeds only while the process list is open and sorted by Network.
            Page(ExpandedDemand.Processes) && (_presentingMonitor.Any(deck => deck.PanelSettings.MonitorSort == ProcessSort.Network) || _pageExtras && _pageProcessNetwork),
            // The adapters' engines alone, for the row's engine boxes.
            gpuEngines: (shown & CompactMonitorItems.Engines) != 0);
    }
    // The page reads the machine's power only where there may be something to read: not once the sampler knows there is neither a power
    // source nor a battery (a desktop with nothing), so such a page does not keep asking.
    private bool PowerKnownToExist => Monitor is null || Monitor.PowerSensor != SensorState.None || Monitor.BatterySensor != SensorState.None || Native.BatteryProvider.SystemHasBattery;
    private bool LoadSettings(string folder)
    {
        var store = new SettingsStore(folder);
        while (true)
        {
            try { Settings = store.Load(); Store = store; return true; }
            catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
            {
                Loc.Use(Loc.SystemLanguage());
                string text = ex is SettingsKeepException keep
                    ? Loc.T($"无法读取设置文件：\n{keep.FilePath}\n\n{keep.Reason.Message}\n\n使用默认设置前需要先另存原文件，但另存失败：{keep.Message}\n\n为避免覆盖原有设置，BrimDeck 暂不启动。请检查磁盘空间和文件夹权限后重试。设置没有改动。取消将退出 BrimDeck。",
                        $"The settings file cannot be read:\n{keep.FilePath}\n\n{keep.Reason.Message}\n\nBefore default settings are used, the original file must be copied aside, and that failed: {keep.Message}\n\nSo that your settings are not overwritten, BrimDeck does not start. Check the free disk space and the folder's permissions, then try again. Your settings have not been changed. Cancel exits BrimDeck.")
                    : Loc.T($"无法打开设置文件：\n{store.FilePath}\n\n{ex.Message}\n\n文件可能正被其他程序占用，或当前用户没有读取权限。设置没有改动。取消将退出 BrimDeck。",
                    $"The settings file cannot be opened:\n{store.FilePath}\n\n{ex.Message}\n\nAnother program may be using it, or you may not have permission to read it. Your settings have not been changed. Cancel exits BrimDeck.");
                if (MessageBox.Show(text, "BrimDeck", MessageBoxButton.RetryCancel, MessageBoxImage.Warning, MessageBoxResult.Retry) != MessageBoxResult.Retry) return false;
            }
        }
    }
    // Like App.Hotkeys in the upstream app, a tray hide lasts for the current session only.
    internal void CheckQuotas(IReadOnlyList<ProviderSnapshot> snapshots) {}
    internal bool ShortcutAvailable => _tray is null || _tray.HotkeyActive;
    private void TogglePanel()
    {
        if (Exiting) return;
        if (UserHidden) ToggleHidden();
        Deck.ToggleByKey();
    }

    internal bool UserHidden { get; private set; }
    internal void ToggleHidden()
    {
        UserHidden = !UserHidden;
        foreach (var deck in Decks.ToList()) deck.ApplySettings();
        if (!UserHidden) _ = Deck.RefreshAutomaticallyAsync();
    }
    public void QueueSave() { _save.Stop(); _save.Start(); }
    private Task _writing = Task.CompletedTask;
    public void FlushSettings()
    {
        _save.Stop();
        string text = Store.Serialize(Settings);
        _writing = _writing.ContinueWith(_ =>
        {
            string? error = null;
            try { Store.Write(text); }
            catch (Exception ex) when (ex is IOException or UnauthorizedAccessException) { error = Loc.T("保存失败，请检查设置目录权限。", "Saving failed. Check the permissions of the settings folder."); }
            if (error is not null || _settingsWindow is not null)
                Dispatcher.BeginInvoke(() => { if (error is null) _settingsWindow?.SaveStatus(""); else _settingsWindow?.SaveStatus(error, true); });
        }, CancellationToken.None, TaskContinuationOptions.None, TaskScheduler.Default);
    }
    private Task _keepingUsage = Task.CompletedTask;
    internal void KeepUsage(Action work)
        => _keepingUsage = _keepingUsage.ContinueWith(_ =>
        {
            try { work(); } catch (Exception ex) when (ex is not OutOfMemoryException) { System.Diagnostics.Debug.WriteLine(ex); }
        }, CancellationToken.None, TaskContinuationOptions.None, TaskScheduler.Default);
    // Before the process ends, the last writes of the settings and the usage readings must have reached the disk (five seconds for both).
    private void FinishWriting() { try { Task.WaitAll([_writing, _keepingUsage], TimeSpan.FromSeconds(5)); } catch (AggregateException) { } }
    public void ExitApplication()
    {
        if (Exiting) return;
        Updates?.Dispose();
        _idleRelease?.Stop();
        Exiting = true; _usageCts.Cancel(); Lifetime.Cancel(); FlushSettings();
        _settingsWindow?.Hide();
        var decks = Decks.ToList();
        int waiting = decks.Count;
        var fallback = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(BrimDeck.MainWindow.PowerOffLength(Settings.AnimationDuration) + 500) };
        bool done = false;
        void End() { if (done) return; done = true; fallback.Stop(); FinishWriting(); Shutdown(); }
        fallback.Tick += (_, _) => End();
        fallback.Start();
        foreach (var deck in decks) deck.PowerOff(() => { if (--waiting <= 0) End(); });
        if (decks.Count == 0) End();
    }
    protected override void OnExit(ExitEventArgs e)
    {

        Exiting = true;
        _usageCts.Cancel(); Lifetime.Cancel();
        Updates?.Dispose();
        if (_save.IsEnabled) FlushSettings();
        _tray?.Dispose();
        _listener?.Unregister(null);
        _settingsEvent?.Dispose();
        DisplayPower.Uninstall();
        Monitor?.Dispose();
        SensorGuard.Finish();
        Usage?.Dispose();
        _prices?.Dispose();
        FinishWriting();
        _mutex?.Dispose();
        base.OnExit(e);
    }
    [DllImport("shell32", CharSet = CharSet.Unicode)] private static extern int SetCurrentProcessExplicitAppUserModelID(string id);
}
