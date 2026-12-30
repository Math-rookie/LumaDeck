// BrimDeck Lite | adapted from v1.4.4 for personal use.
namespace BrimDeck.Core;

// Only explicit executable identities. A general-purpose browser or node host can run unrelated applications.
public static class AiApplications
{
    private static readonly HashSet<string> Clients = new(StringComparer.OrdinalIgnoreCase)
    {
        "codex", "codex-app", "codex-desktop", "codex-windows-sandbox", "chatgpt", "claude", "claude-code",
        "antigravity", "antigravity-ide", "agy", "opencode", "opencode-cli", "opencode-desktop", "cursor",
        "windsurf", "ollama", "ollama app", "lm studio", "gemini", "deepseek", "kimi"
    };
    public static bool Match(ProcessSample sample)
    {
        var name = System.IO.Path.GetFileName(sample.AppKey ?? sample.Name);
        if (name.EndsWith(".exe", StringComparison.OrdinalIgnoreCase)) name = name[..^4];
        return Clients.Contains(name);
    }
}
