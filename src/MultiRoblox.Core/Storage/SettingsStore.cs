using System.Text.Json;
using MultiRoblox.Core.Models;

namespace MultiRoblox.Core.Storage;

/// <summary>Plain-text JSON settings (no secrets live here — the API key is the only sensitive value
/// and is treated as low-value; users can leave the API disabled).</summary>
public sealed class SettingsStore
{
    private static readonly JsonSerializerOptions JsonOpts = new() { WriteIndented = true };
    private readonly string _path;

    public SettingsStore(string path) => _path = path;

    public AppSettings Current { get; private set; } = new();

    public void Load()
    {
        if (!File.Exists(_path)) { Current = new(); return; }
        try
        {
            Current = JsonSerializer.Deserialize<AppSettings>(File.ReadAllText(_path), JsonOpts) ?? new();
        }
        catch
        {
            // Don't silently wipe every setting (Quick Join, favorites, theme…) on a single parse
            // error — keep the unreadable file as <name>.corrupt for diagnosis / manual recovery,
            // then start fresh.
            Current = new();
            try { File.Copy(_path, _path + ".corrupt", overwrite: true); }
            catch { /* best effort */ }
        }
    }

    public void Save()
    {
        Directory.CreateDirectory(Path.GetDirectoryName(_path)!);
        var json = JsonSerializer.Serialize(Current, JsonOpts);

        // Write-then-rename so a crash / power loss mid-write can't leave a truncated settings.json
        // that fails to parse on next start (which used to silently reset Quick Join, favorites, etc.).
        var tmp = _path + ".tmp";
        File.WriteAllText(tmp, json);
        if (File.Exists(_path)) File.Replace(tmp, _path, null);
        else File.Move(tmp, _path);
    }
}
