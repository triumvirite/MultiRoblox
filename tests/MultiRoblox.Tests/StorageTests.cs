using MultiRoblox.Core.Models;
using MultiRoblox.Core.Storage;
using Xunit;

namespace MultiRoblox.Tests;

public class StorageTests
{
    [Fact]
    public void AccountStore_roundtrips_encrypted()
    {
        string path = Path.Combine(Path.GetTempPath(), $"mr-test-{Guid.NewGuid():N}.dat");
        try
        {
            var protector = new SecretProtector();
            var store = new AccountStore(path, protector);
            store.Load();
            store.Add(new Account { Username = "alice", SecurityToken = "SECRET_TOKEN", Group = "Mains" });

            byte[] raw = File.ReadAllBytes(path);
            Assert.DoesNotContain("SECRET_TOKEN", System.Text.Encoding.UTF8.GetString(raw));

            var reopened = new AccountStore(path, new SecretProtector());
            reopened.Load();
            var acc = Assert.Single(reopened.Accounts);
            Assert.Equal("alice", acc.Username);
            Assert.Equal("SECRET_TOKEN", acc.SecurityToken);
            Assert.NotEqual(0, acc.BrowserTrackerId);
        }
        finally
        {
            File.Delete(path);
        }
    }

    [Fact]
    public void Batch_removal_and_reorder_preserve_order_and_notify_once_per_change()
    {
        string path = Path.Combine(Path.GetTempPath(), $"mr-test-{Guid.NewGuid():N}.dat");
        try
        {
            var store = new AccountStore(path, new SecretProtector());
            var ids = Enumerable.Range(0, 100).Select(_ => Guid.NewGuid()).ToArray();
            store.AddMany(ids.Select(id => new Account { Id = id }));
            int changes = 0;
            store.Changed += (_, _) => changes++;

            store.Reorder(ids);
            Assert.Equal(0, changes);
            Array.Reverse(ids);
            store.Reorder(ids);
            Assert.Equal(1, changes);
            store.RemoveMany(ids[1..^1]);
            Assert.Equal(2, changes);

            var reopened = new AccountStore(path, new SecretProtector());
            reopened.Load();
            Assert.Equal(new[] { ids[0], ids[^1] }, reopened.Accounts.Select(a => a.Id));
            Assert.Equal(new[] { 0, 1 }, reopened.Accounts.Select(a => a.Order));
            store.RemoveMany(ids);
            Assert.Equal(3, changes);
            reopened.Load();
            Assert.Empty(reopened.Accounts);
        }
        finally
        {
            File.Delete(path);
        }
    }

    [Fact]
    public void SettingsStore_roundtrips_and_survives_a_corrupt_file()
    {
        string path = Path.Combine(Path.GetTempPath(), $"mr-settings-{Guid.NewGuid():N}.json");
        try
        {
            var store = new SettingsStore(path);
            store.Load();
            store.Current.QuickJoinPlaceId = 987654;
            store.Current.QuickJoinName = "My Game";
            store.Save();

            var reopened = new SettingsStore(path);
            reopened.Load();
            Assert.Equal(987654, reopened.Current.QuickJoinPlaceId);
            Assert.Equal("My Game", reopened.Current.QuickJoinName);

            // A truncated / unparseable file must not throw and must keep a .corrupt copy.
            File.WriteAllText(path, "{ this is not valid json");
            var recovered = new SettingsStore(path);
            recovered.Load();
            Assert.Equal(0, recovered.Current.QuickJoinPlaceId);
            Assert.True(File.Exists(path + ".corrupt"));
        }
        finally
        {
            File.Delete(path);
            File.Delete(path + ".corrupt");
            File.Delete(path + ".tmp");
        }
    }

    [Fact]
    public void Passphrase_layer_requires_correct_passphrase()
    {
        byte[] plain = System.Text.Encoding.UTF8.GetBytes("hello world");
        byte[] blob = new SecretProtector("hunter2").Protect(plain);

        Assert.Throws<UnauthorizedAccessException>(() => new SecretProtector("wrong").Unprotect(blob));
        Assert.Equal(plain, new SecretProtector("hunter2").Unprotect(blob));
    }

    [Fact]
    public void ExtractExe_handles_quoted_command()
    {
        Assert.Equal(@"C:\a b\RobloxPlayerBeta.exe",
            MultiRoblox.Core.Services.RobloxPlayerLocator.ExtractExe("\"C:\\a b\\RobloxPlayerBeta.exe\" \"%1\""));
    }
}
