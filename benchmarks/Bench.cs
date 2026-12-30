using System.Diagnostics;
using System.IO;

internal static class Bench
{
    public static async Task Run(Action<string, int, int> filter, Action<string> update)
    {
        File.WriteAllText("ready.txt", Stopwatch.GetTimestamp().ToString());
        await Task.Delay(4500);
        void Cycle()
        {
            filter("Player04", 0, 100);
            filter("Player04", 2, 5);
            filter("", 2, 25);
            filter("", 0, 500);
            update("Launching");
            update("Running");
        }

        Cycle();
        var timer = Stopwatch.StartNew();
        for (int i = 0; i < 10; i++) Cycle();
        timer.Stop();
        File.WriteAllText("work.txt", ((long)timer.Elapsed.TotalMicroseconds).ToString());
    }
}
