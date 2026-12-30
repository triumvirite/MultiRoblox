using System.Diagnostics;
using MultiRoblox.Core.Models;
using MultiRoblox.Core.Services;
using Xunit;

namespace MultiRoblox.Tests;

public class InstanceManagerTests
{
    [Fact]
    public void Idle_poll_skips_process_scan()
    {
        using var manager = new InstanceManager();
        manager.Poll(() => throw new InvalidOperationException("unexpected scan"));
        Assert.Empty(manager.Snapshot());
    }

    [Fact]
    public void Clients_without_jobs_share_one_fresh_scan_per_poll()
    {
        using var manager = new InstanceManager();
        for (int i = 0; i < 20; i++)
            manager.Register(new Account(), JoinRequest.Place(1), new Process(), null, 100_000_000_000 + i);

        int scans = 0;
        IReadOnlyList<RobloxProcess> Scan()
        {
            scans++;
            return Array.Empty<RobloxProcess>();
        }

        manager.Poll(Scan);
        Assert.Equal(1, scans);
        manager.Poll(Scan);
        Assert.Equal(2, scans);
        Assert.Equal(20, manager.Instances.Count);
        Assert.All(manager.Instances, i => Assert.Equal(InstanceState.Launching, i.State));
    }
}
