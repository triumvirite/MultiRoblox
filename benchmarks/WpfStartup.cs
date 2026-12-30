using System.Windows;
using System.Windows.Threading;
using MultiRoblox.App.ViewModels;
using MultiRoblox.Core.Models;

namespace MultiRoblox.App;

// Substituted in the staging copy only. Never load user accounts or start network/process services.
public partial class App : Application
{
    public static AppServices Services { get; private set; } = null!;
    public void ShutdownApp() => Shutdown();

    protected override void OnStartup(StartupEventArgs e)
    {
        base.OnStartup(e);
        if (!e.Args.Contains("--benchmark")) { Shutdown(2); return; }
        Services = new AppServices();
        Services.Accounts.SeedBenchmark(Enumerable.Range(0, 500).Select(i => new Account
        {
            Username = $"Player{i:0000}", Order = i, Categories = new() { $"Team {i % 20 + 1:00}" },
        }));

        var vm = new MainViewModel(Services);
        for (int i = 0; i < 10; i++)
        {
            var account = vm.Accounts[i];
            account.IsInGame = true;
            vm.Instances.Add(new InstanceItemViewModel(new RobloxInstance
            {
                AccountId = account.Id, AccountLabel = account.Label, PlaceId = 10000 + i,
                State = InstanceState.Running,
            }));
        }

        var window = new MainWindow
        {
            DataContext = vm, WindowStartupLocation = WindowStartupLocation.Manual,
            Left = -20000, Top = -20000, ShowInTaskbar = false, ShowActivated = false,
        };
        window.ContentRendered += Ready;
        window.Show();

        void Flush()
        {
            window.UpdateLayout();
            Dispatcher.Invoke(() => { }, DispatcherPriority.Background);
        }

        void Filter(string query, int team, int expected)
        {
            vm.SearchText = query;
            vm.SelectedCategory = team == 0 ? MainViewModel.AllCategories : $"Team {team:00}";
            Flush();
            if (window.AccountList.Items.Count != expected) throw new InvalidOperationException("Filter count");
        }

        void Update(string state)
        {
            foreach (var row in vm.Instances) row.StateText = state;
            Flush();
            if (vm.Instances.Count != 10) throw new InvalidOperationException("Session count");
        }

        async void Ready(object? sender, EventArgs args)
        {
            window.ContentRendered -= Ready;
            if (!window.IsVisible || window.AccountList.Items.Count != 500 || vm.Instances.Count != 10)
                throw new InvalidOperationException("Initial layout");
            await Bench.Run(Filter, Update);
            Shutdown();
            Services.Dispose();
        }
    }
}
