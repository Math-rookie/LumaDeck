using System.Diagnostics;
using System.IO;
using System.Text.Json;
using System.Windows;
using System.Windows.Threading;

namespace AFMediaBar.Classes.Services;

internal readonly record struct LumaDockState(
    bool DockVisible,
    bool Maximized,
    bool Fullscreen,
    int MonX,
    int MonY,
    int MonW,
    int MonH,
    double Scale,
    double SlotLeftDip,
    double SlotRightDip,
    double BottomDip,
    double HeightDip,
    double CornerPct,
    bool Dark);

internal readonly record struct LumaMusicPrefs(
    bool GlobalLyrics,
    bool GlobalLocked,
    bool GlobalFullscreen,
    bool GlobalHoverFade);

internal sealed record LumaGlobalPosition(string DeviceId, double X, double Y);

internal sealed record LumaDockMusicPosition(double CenterRatio);

/// <summary>
/// Hosts Melos directly inside LumaDeck via stdin/stdout line IPC and parent PID watchdog.
/// </summary>
internal static class LumaHostBridge
{
    private static readonly object WriteGate = new();
    private static int _listening;

    internal static bool IsHosted { get; private set; }
    internal static int ParentPid { get; private set; }
    internal static string? DataDir { get; private set; }
    internal static string? OnDemandTarget { get; private set; }
    internal static Rect? InitialAnchorPhysicalRect { get; private set; }
    internal static bool IsOnDemand => IsHosted && !string.IsNullOrEmpty(OnDemandTarget);

    internal static LumaDockState? LastState { get; private set; }
    internal static LumaMusicPrefs LastPrefs { get; private set; } = new(true, false, false, true);

    internal static event Action<LumaDockState>? StateChanged;
    internal static event Action<LumaMusicPrefs>? PrefsChanged;
    internal static event Action? ResetGlobalPosRequested;
    internal static event Action? ResetDockPosRequested;
    internal static event Action<Rect?>? OpenPanelRequested;
    internal static event Action? OpenFocusRequested;
    internal static event Action? OpenSettingsRequested;
    internal static event Action? QuitRequested;

    internal static void ConfigureFromArgs(string[] args)
    {
        int parentPid = 0;
        string? dataDir = null;
        string? onDemand = null;
        for (int i = 0; i < args.Length; i++)
        {
            if (string.Equals(args[i], "--luma-parent", StringComparison.OrdinalIgnoreCase) &&
                i + 1 < args.Length && int.TryParse(args[i + 1], out int parsed) && parsed > 0)
            {
                parentPid = parsed;
                i++;
            }
            else if (string.Equals(args[i], "--luma-data-dir", StringComparison.OrdinalIgnoreCase) &&
                     i + 1 < args.Length && !string.IsNullOrWhiteSpace(args[i + 1]))
            {
                dataDir = args[i + 1].Trim();
                i++;
            }
            else if (string.Equals(args[i], "--luma-ondemand", StringComparison.OrdinalIgnoreCase) &&
                     i + 1 < args.Length && !string.IsNullOrWhiteSpace(args[i + 1]))
            {
                onDemand = args[i + 1].Trim().ToLowerInvariant();
                i++;
            }
            else if (string.Equals(args[i], "--luma-anchor", StringComparison.OrdinalIgnoreCase) &&
                     i + 1 < args.Length && !string.IsNullOrWhiteSpace(args[i + 1]))
            {
                InitialAnchorPhysicalRect = TryParseAnchorCsv(args[i + 1].Trim());
                i++;
            }
        }

        if (parentPid <= 0)
        {
            IsHosted = false;
            return;
        }

        IsHosted = true;
        ParentPid = parentPid;
        OnDemandTarget = onDemand;
        if (!string.IsNullOrWhiteSpace(dataDir))
        {
            try
            {
                string full = Path.GetFullPath(dataDir);
                Directory.CreateDirectory(full);
                SeedSettingsFromStandaloneIfMissing(full);
                DataDir = full;
            }
            catch
            {
                DataDir = null;
            }
        }
    }

    private static void SeedSettingsFromStandaloneIfMissing(string targetDir)
    {
        string targetSettings = Path.Combine(targetDir, "settings.json");
        if (File.Exists(targetSettings))
            return;
        string standalone = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
            "AFMediaBar", "settings.json");
        if (File.Exists(standalone))
        {
            try { File.Copy(standalone, targetSettings, overwrite: false); }
            catch { }
        }
    }

    private static string GlobalPosPath => Path.Combine(
        DataDir ?? SettingsPersistenceService.ResolveDefaultDataDirectory(),
        "luma-global-pos.json");

    private static string DockMusicPosPath => Path.Combine(
        DataDir ?? SettingsPersistenceService.ResolveDefaultDataDirectory(),
        "luma-dock-music-pos.json");

    internal static LumaDockMusicPosition? LoadDockMusicPosition()
    {
        try
        {
            string path = DockMusicPosPath;
            if (!File.Exists(path)) return null;
            var pos = JsonSerializer.Deserialize<LumaDockMusicPosition>(File.ReadAllText(path));
            if (pos is null || !double.IsFinite(pos.CenterRatio)) return null;
            return new LumaDockMusicPosition(Math.Clamp(pos.CenterRatio, 0.0, 1.0));
        }
        catch
        {
            return null;
        }
    }

    internal static void SaveDockMusicPosition(LumaDockMusicPosition? pos)
    {
        try
        {
            string path = DockMusicPosPath;
            if (pos is null)
            {
                if (File.Exists(path)) File.Delete(path);
                return;
            }
            Directory.CreateDirectory(Path.GetDirectoryName(path)!);
            File.WriteAllText(path, JsonSerializer.Serialize(new LumaDockMusicPosition(Math.Clamp(pos.CenterRatio, 0.0, 1.0))));
        }
        catch { }
    }

    internal static LumaGlobalPosition? LoadGlobalPosition()
    {
        try
        {
            string path = GlobalPosPath;
            if (!File.Exists(path)) return null;
            return JsonSerializer.Deserialize<LumaGlobalPosition>(File.ReadAllText(path));
        }
        catch
        {
            return null;
        }
    }

    internal static void SaveGlobalPosition(LumaGlobalPosition? pos)
    {
        try
        {
            string path = GlobalPosPath;
            if (pos is null)
            {
                if (File.Exists(path)) File.Delete(path);
                return;
            }
            Directory.CreateDirectory(Path.GetDirectoryName(path)!);
            File.WriteAllText(path, JsonSerializer.Serialize(pos));
        }
        catch { }
    }

    internal static void SendToParent(string line)
    {
        if (!IsHosted) return;
        try
        {
            lock (WriteGate)
            {
                Console.Out.WriteLine(line);
                Console.Out.Flush();
            }
        }
        catch { }
    }

    internal static void StartListening(Dispatcher dispatcher)
    {
        if (!IsHosted || Interlocked.Exchange(ref _listening, 1) != 0)
            return;

        // Parent process watchdog ensures zero orphaned music process if host crashes.
        var watchdog = new Thread(() =>
        {
            try
            {
                using var parent = Process.GetProcessById(ParentPid);
                parent.WaitForExit();
            }
            catch { }
            RequestHostShutdown(dispatcher);
        })
        { IsBackground = true, Name = "LumaMusic.ParentWatch" };
        watchdog.Start();

        var reader = new Thread(() =>
        {
            try
            {
                string? line;
                while ((line = Console.In.ReadLine()) is not null)
                {
                    if (string.IsNullOrWhiteSpace(line)) continue;
                    HandleLine(dispatcher, line.Trim());
                }
            }
            catch { }
            RequestHostShutdown(dispatcher);
        })
        { IsBackground = true, Name = "LumaMusic.PipeReader" };
        reader.Start();
    }

    private static void RequestHostShutdown(Dispatcher dispatcher)
    {
        try
        {
            if (!dispatcher.HasShutdownStarted)
                dispatcher.BeginInvoke(() => QuitRequested?.Invoke(), DispatcherPriority.Send);
        }
        catch { }
    }

    private static void HandleLine(Dispatcher dispatcher, string line)
    {
        var parts = line.Split(' ', StringSplitOptions.RemoveEmptyEntries);
        if (parts.Length == 0) return;

        switch (parts[0])
        {
            case "state" when parts.Length >= 15:
                if (TryParseState(parts, out var state))
                {
                    LastState = state;
                    dispatcher.BeginInvoke(() => StateChanged?.Invoke(state), DispatcherPriority.Normal);
                }
                break;
            case "prefs" when parts.Length >= 5:
                if (TryParsePrefs(parts, out var prefs))
                {
                    LastPrefs = prefs;
                    dispatcher.BeginInvoke(() => PrefsChanged?.Invoke(prefs), DispatcherPriority.Normal);
                }
                break;
            case "reset-global-pos":
                dispatcher.BeginInvoke(() => ResetGlobalPosRequested?.Invoke(), DispatcherPriority.Normal);
                break;
            case "reset-dock-pos":
                dispatcher.BeginInvoke(() => ResetDockPosRequested?.Invoke(), DispatcherPriority.Normal);
                break;
            case "open-panel":
                Rect? anchor = null;
                if (parts.Length >= 5 &&
                    int.TryParse(parts[1], out int ax) &&
                    int.TryParse(parts[2], out int ay) &&
                    int.TryParse(parts[3], out int aw) &&
                    int.TryParse(parts[4], out int ah) &&
                    aw > 0 && ah > 0)
                {
                    anchor = new Rect(ax, ay, aw, ah);
                }
                dispatcher.BeginInvoke(() => OpenPanelRequested?.Invoke(anchor), DispatcherPriority.Normal);
                break;
            case "open-focus":
                dispatcher.BeginInvoke(() => OpenFocusRequested?.Invoke(), DispatcherPriority.Normal);
                break;
            case "open-settings":
                dispatcher.BeginInvoke(() => OpenSettingsRequested?.Invoke(), DispatcherPriority.Normal);
                break;
            case "quit":
                RequestHostShutdown(dispatcher);
                break;
        }
    }

    private static Rect? TryParseAnchorCsv(string value)
    {
        var p = value.Split(',', StringSplitOptions.RemoveEmptyEntries);
        if (p.Length != 4) return null;
        if (!int.TryParse(p[0], out int x) ||
            !int.TryParse(p[1], out int y) ||
            !int.TryParse(p[2], out int w) ||
            !int.TryParse(p[3], out int h) ||
            w <= 0 || h <= 0)
            return null;
        return new Rect(x, y, w, h);
    }

    private static bool TryParseState(string[] p, out LumaDockState state)
    {
        state = default;
        var inv = System.Globalization.CultureInfo.InvariantCulture;
        if (!int.TryParse(p[1], out int dockVis) ||
            !int.TryParse(p[2], out int max) ||
            !int.TryParse(p[3], out int full) ||
            !int.TryParse(p[4], out int mx) ||
            !int.TryParse(p[5], out int my) ||
            !int.TryParse(p[6], out int mw) ||
            !int.TryParse(p[7], out int mh) ||
            !int.TryParse(p[8], out int scaleMilli) ||
            !double.TryParse(p[9], System.Globalization.NumberStyles.Float, inv, out double sl) ||
            !double.TryParse(p[10], System.Globalization.NumberStyles.Float, inv, out double sr) ||
            !double.TryParse(p[11], System.Globalization.NumberStyles.Float, inv, out double bot) ||
            !double.TryParse(p[12], System.Globalization.NumberStyles.Float, inv, out double h) ||
            !double.TryParse(p[13], System.Globalization.NumberStyles.Float, inv, out double corner) ||
            !int.TryParse(p[14], out int dark))
            return false;

        state = new LumaDockState(
            dockVis != 0,
            max != 0,
            full != 0,
            mx, my, mw, mh,
            Math.Max(0.5, scaleMilli / 1000.0),
            sl, sr, bot, h, corner,
            dark != 0);
        return true;
    }

    private static bool TryParsePrefs(string[] p, out LumaMusicPrefs prefs)
    {
        prefs = default;
        if (!int.TryParse(p[1], out int g) ||
            !int.TryParse(p[2], out int locked) ||
            !int.TryParse(p[3], out int full) ||
            !int.TryParse(p[4], out int hoverFade))
            return false;
        prefs = new LumaMusicPrefs(g != 0, locked != 0, full != 0, hoverFade != 0);
        return true;
    }
}
