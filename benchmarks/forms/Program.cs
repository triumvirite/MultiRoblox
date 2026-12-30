// Reduced C# control for the same two-list UI as the Win32 prototype.
internal static class Program
{
    [STAThread]
    private static void Main(string[] args)
    {
        if (!args.Contains("--benchmark")) return;
        ApplicationConfiguration.Initialize();
        var accounts = Enumerable.Range(0, 500)
            .Select(i => (Name: $"Player{i:0000}", Team: i % 20 + 1)).ToArray();
        using var window = new Form
        {
            StartPosition = FormStartPosition.Manual, Location = new Point(-20000, -20000),
            Size = new Size(1000, 640), ShowInTaskbar = false, Font = new Font("Segoe UI", 12),
        };
        var search = new TextBox { Bounds = new Rectangle(26, 136, 177, 28) };
        var teams = new ComboBox { Bounds = new Rectangle(213, 136, 161, 28), DropDownStyle = ComboBoxStyle.DropDownList };
        teams.Items.Add("All Accounts");
        for (int i = 1; i <= 20; i++) teams.Items.Add($"Team {i:00}");
        var rows = new ListBox { Bounds = new Rectangle(26, 177, 348, 343) };
        var sessions = new ListBox { Bounds = new Rectangle(407, 177, 545, 343) };
        var count = new Label { Bounds = new Rectangle(26, 523, 348, 27) };
        window.Controls.AddRange(new Control[] { search, teams, rows, sessions, count,
            new Label { Text = "MultiRoblox / Forms control", AutoSize = true, Location = new Point(26, 20) },
            new Label { Text = "Search accounts", AutoSize = true, Location = new Point(26, 108) },
            new Label { Text = "Simulated instances", AutoSize = true, Location = new Point(407, 127) },
        });

        void Refill()
        {
            string query = search.Text;
            int team = teams.SelectedIndex;
            rows.BeginUpdate();
            rows.Items.Clear();
            foreach (var a in accounts)
                if ((team == 0 || a.Team == team) && a.Name.Contains(query, StringComparison.OrdinalIgnoreCase))
                    rows.Items.Add($"{a.Name}       Team {a.Team:00}");
            rows.EndUpdate();
            count.Text = $"{rows.Items.Count} of 500 accounts";
        }

        void Filter(string query, int team, int expected)
        {
            search.Text = query;
            teams.SelectedIndex = team;
            rows.Update();
            count.Update();
            if (rows.Items.Count != expected) throw new InvalidOperationException("Filter count");
        }

        void Update(string state)
        {
            sessions.BeginUpdate();
            sessions.Items.Clear();
            for (int i = 0; i < 10; i++) sessions.Items.Add($"{accounts[i].Name}      Place {10000 + i}      {state}");
            sessions.EndUpdate();
            sessions.Update();
            if (sessions.Items.Count != 10) throw new InvalidOperationException("Session count");
        }

        search.TextChanged += (_, _) => Refill();
        teams.SelectedIndexChanged += (_, _) => Refill();
        teams.SelectedIndex = 0;
        Update("Running");
        window.Shown += async (_, _) =>
        {
            window.Refresh();
            if (!window.Visible || rows.Items.Count != 500) throw new InvalidOperationException("Initial layout");
            await Bench.Run(Filter, Update);
            window.Close();
        };
        Application.Run(window);
    }
}
