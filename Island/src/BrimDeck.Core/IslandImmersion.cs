namespace BrimDeck.Core;

// The parent sees the actual foreground and knows when it released the taskbar space.
// Keep its answer local to this pipe session. Never change the user's window rules.
public sealed class IslandImmersion
{
    public WindowBehavior? Forced { get; private set; }
    private string? _lastIndicator;

    public bool Update(string command)
    {
        WindowBehavior? next = command switch
        {
            "immersion normal" or "immersion maximized" => WindowBehavior.Line,
            "immersion fullscreen" => WindowBehavior.Hide,
            "immersion off" => null,
            _ => Forced
        };
        if (Forced == next) return false;
        Forced = next;
        if (next is null) _lastIndicator = null;
        return true;
    }

    public WindowBehavior Resolve(DeckSettings settings, ScreenContext context, string? name, string? path, ScreenContext? background)
        => Forced ?? settings.Behavior(context, name, path, background);

    // Only normalized DIP dimensions and the resolved theme color leave this component.
    public string? Indicator(DeckSettings settings, byte red, byte green, byte blue)
    {
        if (Forced is null) return null;
        string line = FormattableString.Invariant($"indicator {settings.LineLength:R} {settings.LineThickness:R} {red:X2}{green:X2}{blue:X2}\n");
        if (line == _lastIndicator) return null;
        _lastIndicator = line;
        return line;
    }
}
