// Cold, rebuildable WPF state only. Never trim another process or the Windows working set.
using System.Windows.Threading;
using BrimDeck.Core;

namespace BrimDeck;

public partial class App
{
    private DispatcherTimer? _idleRelease;
    private long _lastCollection;
    private int _busyRetries;
    private bool _firstReadFinished;

    // The first sync can finish well after the shell appears. Give the transient
    // parser buffers and the asynchronous summary writer time to leave scope.
    internal void FirstUsageReadCompleted()
    {
        if (_firstReadFinished) return;
        _firstReadFinished = true;
        ScheduleIdleRelease();
    }

    // One deferred pass after a close, not a periodic wakeup. Repeated visits
    // restart the quiet period. A settings dialog or a pinned panel keeps its UI.
    internal void ScheduleIdleRelease()
    {
        if (Exiting || _settingsWindow is not null || MemoryPlan.KeepCaches) return;
        if (_idleRelease is null)
        {
            _idleRelease = new DispatcherTimer(DispatcherPriority.ApplicationIdle);
            _idleRelease.Tick += (_, _) => ReleaseColdViews();
        }
        _idleRelease.Stop();
        _busyRetries = 2;
        _idleRelease.Interval = TimeSpan.FromSeconds(Settings.MemoryMode == MemoryMode.Saver ? 10 : 16);
        _idleRelease.Start();
    }

    private void ReleaseColdViews()
    {
        _idleRelease!.Stop();
        if (Exiting || MemoryPlan.KeepCaches || _settingsWindow is not null) return;
        // A passing hover or an in-flight refresh should not forfeit the
        // only startup release. A later panel close will start a new request.
        if (Decks.Any(deck => !deck.CanReleaseColdViews))
        {
            if (_busyRetries > 0)
            {
                _busyRetries--;
                _idleRelease.Interval = TimeSpan.FromSeconds(10);
                _idleRelease.Start();
            }
            return;
        }

        foreach (var deck in Decks) deck.ReleaseColdViews();
        // Give the dispatcher a turn to detach unloaded visuals before considering
        // a collection. Leave the hot path, frame rate and sampling cadence alone.
        Dispatcher.InvokeAsync(() =>
        {
            if (Exiting || MemoryPlan.KeepCaches || _settingsWindow is not null || _idleRelease.IsEnabled ||
                Decks.Any(deck => !deck.CanReleaseColdViews)) return;
            long now = Environment.TickCount64;
            // If the first visit was shortly after startup, keep that close
            // pending until its cooldown expires. Never collect during a frame.
            if (_lastCollection != 0 && now - _lastCollection < 90_000)
            {
                _idleRelease.Interval = TimeSpan.FromMilliseconds(90_000 - (now - _lastCollection));
                _idleRelease.Start();
                return;
            }
            _lastCollection = now;
            GC.Collect(GC.MaxGeneration, GCCollectionMode.Aggressive, blocking: true, compacting: true);
            // Only ask Windows to decommit unused heap blocks in this process.
            // No working-set eviction or page scanning.
            HeapPages.OptimizeHeaps();
        }, DispatcherPriority.SystemIdle);
    }
}

public partial class MainWindow
{
    internal bool CanReleaseColdViews => !_refreshing && !_expanded && !_preview && !_moveArmed && !_pointerInside
        && !Resizing && !_morphingShape && !_poweringOff && !_booting && !_bootWaiting
        && _detailPopup is null && !ToolbarMenuOpen && !_hover.IsEnabled;

    internal void ReleaseColdViews()
    {
        // Keep the monitor layout, card positions and live samples for the next frame.
        // Heavy text and trace drawings are reproducible from that state.
        if (_monitorView is not null) MonitorDraw.ClearStaticCaches();
        // A current dashboard can open immediately. A hidden page or a build
        // invalidated by a new snapshot will be reconstructed on demand.
        if (IsUsagePage && _usageBuilt is not null) return;
        if (_usageBuilt is not null || UsageHome.Children.Count != 0 || StatisticsBody.Children.Count != 0)
        {
            ReleaseUsagePageState();
            ClearModelDetailsStaticCaches();
        }
    }
}
