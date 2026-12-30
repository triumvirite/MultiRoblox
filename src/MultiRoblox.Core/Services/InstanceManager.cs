using System.Collections.ObjectModel;
using System.Diagnostics;
using Microsoft.Extensions.Logging;
using MultiRoblox.Core.Models;

namespace MultiRoblox.Core.Services;

/// <summary>
/// Tracks the Roblox clients we launched and tears them down reliably. Each instance is a job object
/// (<see cref="RobloxProcessGroup"/>); killing = TerminateJobObject, which takes the whole tree
/// including RobloxCrashHandler and any self-relaunch, so the tray icon actually goes away.
///
/// All teardown runs on background threads — the UI never blocks on process kills. Every operation
/// is defensive: an already-gone / unknown instance is a no-op, not a crash.
/// </summary>
public sealed class InstanceManager : IDisposable
{
    private readonly ILogger<InstanceManager>? _log;
    private readonly ObservableCollection<RobloxInstance> _instances = new();
    private readonly object _gate = new();
    private readonly Timer _poll;
    private WindowLifetimeWatcher? _windows;
    private int _polling;
    private long _nextSweep;
    private volatile bool _disposed;

    public InstanceManager(ILogger<InstanceManager>? log = null)
    {
        _log = log;
        Instances = new(_instances);
        _poll = new Timer(_ => SafePoll());
    }

    public ReadOnlyObservableCollection<RobloxInstance> Instances { get; }

    /// <summary>Raised (off the UI thread) whenever an instance's state changes or it's removed.</summary>
    public event EventHandler<RobloxInstance>? InstanceChanged;

    public IReadOnlyList<RobloxInstance> Snapshot()
    {
        lock (_gate) return _instances.ToArray();
    }

    // --- registration -------------------------------------------------

    /// <summary>Takes ownership of the launched process and job until the instance is removed.</summary>
    public RobloxInstance Register(Account account, JoinRequest join,
        Process process, RobloxProcessGroup? group, long browserTrackerId)
    {
        var inst = new RobloxInstance
        {
            AccountId = account.Id,
            AccountLabel = account.DisplayLabel,
            BrowserTrackerId = browserTrackerId,
            PlaceId = join.PlaceId,
            JobId = join.JobId,
            Group = group,
            RootPid = SafePid(process),
            RootProcess = process,
        };

        lock (_gate)
        {
            inst.CascadeSlot = _instances.Count;   // 0 for the first, 1 for the next, …
            _instances.Add(inst);
            if (_instances.Count == 1)
                _poll.Change(TimeSpan.FromSeconds(2), TimeSpan.FromSeconds(3));
            if (inst.RootPid > 0)
            {
                _windows ??= new WindowLifetimeWatcher(_log);
                _windows.Watch(inst.RootPid, SafePoll);
                try
                {
                    process.Exited += (_, _) => SafePoll();
                    process.EnableRaisingEvents = true;
                }
                catch { }   // polling still covers a fast exit
            }
        }

        _log?.LogInformation("Registered instance {Id} ({Account}) root pid {Pid}", inst.Id, account.Username, inst.RootPid);
        return inst;
    }

    private bool Remove(RobloxInstance inst, InstanceState state)
    {
        WindowLifetimeWatcher? stopped = null;
        lock (_gate)
        {
            if (_disposed || !_instances.Remove(inst)) return false;
            inst.State = state;
            _windows?.Unwatch(inst.RootPid);
            if (_instances.Count == 0)
            {
                _poll.Change(Timeout.Infinite, Timeout.Infinite);
                stopped = _windows;
                _windows = null;
                WindowArranger.Reset();
            }
        }
        inst.RootProcess?.Dispose();
        inst.RootProcess = null;
        if (stopped is not null) Task.Run(stopped.Dispose);
        return true;
    }

    // --- explicit teardown -----------------------------------------

    /// <summary>"Leave" — kill this instance's group and drop it. Safe on an already-gone instance.</summary>
    public void Terminate(RobloxInstance? inst)
    {
        if (inst is null || !Remove(inst, InstanceState.Terminated)) return;
        Task.Run(() => KillGroup(inst, "terminate"));
        RaiseChanged(inst);
    }

    /// <summary>"Close all" — tear down every tracked instance, plus a sweep for anything ours left over.</summary>
    public void TerminateAll()
    {
        foreach (var i in Snapshot()) Terminate(i);
        Task.Run(SweepOrphans);
    }

    /// <summary>
    /// Synchronous teardown for app shutdown — the process is about to exit, so there's no time for
    /// the usual background kill tasks. TerminateJobObject is instant and atomic.
    /// </summary>
    public void KillAllNow()
    {
        foreach (var i in Snapshot())
        {
            try { i.Group?.KillAll(); } catch { }
            try { i.Group?.Dispose(); } catch { }
            i.Group = null;
        }
        try { SweepOrphans(); } catch { }
    }

    // --- kill mechanics (background only) --------------------------

    private void KillGroup(RobloxInstance inst, string reason)
    {
        try
        {
            _log?.LogInformation("Killing instance {Id} ({Reason})", inst.Id, reason);
            inst.Group?.KillAll();

            // Backstop: anything carrying our tracker id / place id that the job missed.
            for (int pass = 0; pass < 2; pass++)
            {
                bool killedAny = false;
                foreach (var p in SafeScan())
                    if (p.CommandLine.Contains(inst.BrowserTrackerId.ToString()) ||
                        p.CommandLine.Contains($"placeId={inst.PlaceId}") ||
                        p.Pid == inst.RootPid)
                        killedAny |= SafeKill(p.Pid);
                if (!killedAny) break;
                Thread.Sleep(700); // let a relaunch appear, then hit it again
            }
        }
        catch (Exception ex) { _log?.LogWarning(ex, "KillGroup failed for {Id}", inst.Id); }
        finally
        {
            try { inst.Group?.Dispose(); } catch { }
            inst.Group = null;
        }
    }

    private void SweepOrphans()
    {
        var ours = Snapshot().Select(i => i.BrowserTrackerId.ToString()).ToHashSet();
        if (ours.Count == 0) return;
        foreach (var p in SafeScan())
            if (ours.Any(t => p.CommandLine.Contains(t)))
                SafeKill(p.Pid);
    }

    // --- passive detection ---------------------------------------

    private void SafePoll()
    {
        if (_disposed || Interlocked.Exchange(ref _polling, 1) != 0) return;
        try { Poll(SafeScan); }
        catch (Exception ex) { _log?.LogDebug(ex, "poll failed"); }
        finally { Volatile.Write(ref _polling, 0); }
    }

    internal void Poll(Func<IReadOnlyList<RobloxProcess>> scan)
    {
        IReadOnlyList<RobloxProcess>? processes = null;
        long now = Environment.TickCount64;
        bool sweep = now >= _nextSweep;
        if (sweep) _nextSweep = now + 30_000;
        foreach (var inst in Snapshot())
        {
            if (_disposed || inst.State is InstanceState.Terminated) continue;

            // A visible window still owned by this job needs no Process lookup or desktop enumeration.
            var pids = inst.Group?.Pids() ?? Array.Empty<int>();
            int windowPid = WindowLifetimeWatcher.VisibleOwner(inst.WindowHandle);
            bool alive = windowPid > 0 && pids.Contains(windowPid);
            if (!alive)
            {
                windowPid = 0;
                inst.WindowHandle = IntPtr.Zero;
                foreach (int pid in pids)
                {
                    alive |= InspectProcess(inst, pid, out windowPid);
                    if (windowPid > 0) break;
                }
            }

            // Share one WMI snapshot across all launches, missing windows and periodic sweeps.
            if (sweep || !inst.HadWindow || windowPid == 0)
            {
                processes ??= scan();
                string tracker = inst.BrowserTrackerId.ToString();
                foreach (var p in processes)
                {
                    if (pids.Contains(p.Pid)) continue;
                    bool client = p.CommandLine.Contains(tracker);
                    if (!client && !(p.Name.Contains("Crash", StringComparison.OrdinalIgnoreCase) && pids.Contains(p.ParentPid)))
                        continue;
                    inst.Group?.Adopt(p.Pid);
                    if (client && windowPid == 0)
                        alive |= InspectProcess(inst, p.Pid, out windowPid);
                }
            }

            bool hasWindow = windowPid > 0;
            if (hasWindow)
            {
                inst.HadWindow = true;
                inst.WindowGoneSince = null;
                if (!inst.Positioned)
                {
                    inst.Positioned = true;
                    int slot = inst.CascadeSlot;
                    Task.Run(() => WindowArranger.Place(windowPid, slot));
                }
            }

            bool graceOver = (DateTimeOffset.Now - inst.LaunchedAt).TotalSeconds >= 25;

            // window gone while a process lives = closed to the tray; debounce transient hides
            bool windowMissing = alive && inst.HadWindow && !hasWindow;
            if (windowMissing) inst.WindowGoneSince ??= DateTimeOffset.Now;
            bool closedToTray = windowMissing && (DateTimeOffset.Now - inst.WindowGoneSince!.Value).TotalSeconds >= 2;

            bool processGone = !alive && graceOver;

            if (closedToTray || processGone)
            {
                if (!Remove(inst, InstanceState.Closed)) continue;
                _log?.LogInformation("Instance {Id} gone ({Why})", inst.Id, closedToTray ? "tray-closed" : "exited");
                Task.Run(() => KillGroup(inst, "detected-closed"));
                RaiseChanged(inst);
            }
            else if (alive && hasWindow && inst.State != InstanceState.Running)
            {
                lock (_gate)
                {
                    if (_disposed || inst.State != InstanceState.Launching) continue;
                    inst.State = InstanceState.Running;
                }
                RaiseChanged(inst);
            }
        }
    }

    private static bool InspectProcess(RobloxInstance inst, int pid, out int windowPid)
    {
        windowPid = 0;
        try
        {
            using var p = Process.GetProcessById(pid);
            if (p.HasExited || p.ProcessName.Contains("Crash", StringComparison.OrdinalIgnoreCase)) return false;
            inst.WindowHandle = p.MainWindowHandle;
            if (inst.WindowHandle != IntPtr.Zero) windowPid = pid;
            return true;
        }
        catch { return false; }
    }

    // --- helpers ------------------------------------------------

    private static int SafePid(Process p)
    {
        try { return p.HasExited ? 0 : p.Id; } catch { return 0; }
    }

    private static IReadOnlyList<RobloxProcess> SafeScan()
    {
        try { return ProcessScanner.Scan(); } catch { return Array.Empty<RobloxProcess>(); }
    }

    private bool SafeKill(int pid)
    {
        if (pid <= 0) return false;
        try
        {
            using var p = Process.GetProcessById(pid);
            if (p.HasExited) return false;
            p.Kill(entireProcessTree: true);
            _log?.LogInformation("killed pid {Pid}", pid);
            return true;
        }
        catch (ArgumentException) { return false; }        // already gone
        catch (InvalidOperationException) { return false; } // already gone
        catch (Exception ex) { _log?.LogDebug(ex, "kill pid {Pid} failed", pid); return false; }
    }

    private void RaiseChanged(RobloxInstance inst)
    {
        try { InstanceChanged?.Invoke(this, inst); }
        catch (Exception ex) { _log?.LogDebug(ex, "InstanceChanged handler threw"); }
    }

    public void Dispose()
    {
        lock (_gate)
        {
            _disposed = true;
            _poll.Dispose();
        }
        _windows?.Dispose();
        foreach (var i in Snapshot())
        {
            i.RootProcess?.Dispose();
            try { i.Group?.Dispose(); } catch { }
        }
    }
}
