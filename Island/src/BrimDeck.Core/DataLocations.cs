// BrimDeck Lite | adapted from BrimDeck v1.4.4 for personal use.
namespace BrimDeck.Core;
public sealed record DataLocations(string CodexHome, IReadOnlyList<string> AntigravityConversations, string OpenCodeData, string OpenCodeDatabase)
{
    public static DataLocations Detect()
    {
        var home = Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
        var codex = Environment.GetEnvironmentVariable("CODEX_HOME");
        var data = OpenCodeUsage.DataFolder(home,Environment.GetEnvironmentVariable("XDG_DATA_HOME"));
        return new(string.IsNullOrWhiteSpace(codex) ? Path.Combine(home, ".codex") : codex,
            AntigravityUsage.Folders(home), data, OpenCodeUsage.Database(data, Environment.GetEnvironmentVariable("OPENCODE_DB")));
    }
}
