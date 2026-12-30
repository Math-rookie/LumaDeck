// BrimDeck Lite | adapted from BrimDeck v1.4.4 for personal use.
namespace BrimDeck.Core;

// The pages of the open panel, in one place: their order in the page switch, whether each is shown, the size each asks for,
// and which page the panel falls back to. The panel and the settings window ask here instead of comparing pages themselves.
public static class DeckPages
{
    // The four slots are stable even when an older Lite profile recorded only two pages.
    public static readonly IReadOnlyList<DeckPage> Order = [DeckPage.Usage, DeckPage.Statistics, DeckPage.Monitor, DeckPage.Processes];
    public static List<DeckPage> Normalize(IEnumerable<DeckPage>? order) => [.. Order];

    public static bool Shown(DeckSettings settings, DeckPage page) => page switch
    {
        DeckPage.Usage or DeckPage.Statistics => settings.UsagePage, DeckPage.Monitor or DeckPage.Processes => settings.MonitorPage, _ => false
    };

    public static IReadOnlyList<DeckPage> Visible(DeckSettings settings) => settings.PageOrder.Where(page => Shown(settings, page)).ToList();

    public static DeckPage FirstVisible(DeckSettings settings)
    {
        foreach (var page in settings.PageOrder)
            if (Shown(settings, page)) return page;
        return DeckPage.Usage;
    }

    // The page shown when wanted is asked for: wanted while it is shown, otherwise the first shown page in switch order.
    // With every page switched off it is the usage page, which then says that it is off.
    public static DeckPage Resolve(DeckSettings settings, DeckPage wanted)
        => Shown(settings, wanted) ? wanted : FirstVisible(settings);

    // The page the panel opens on; null keeps the last viewed page. Hover follows the part under the pointer, which the panel
    // itself finds (MainWindow.Hover.cs), and keeps the last viewed page elsewhere.
    public static DeckPage? Opening(DefaultDeckPage choice) => choice switch
    {
        DefaultDeckPage.Usage => DeckPage.Usage, DefaultDeckPage.Monitor => DeckPage.Monitor,
        DefaultDeckPage.Statistics => DeckPage.Statistics, DefaultDeckPage.Processes => DeckPage.Processes, _ => null
    };

    // One pair of user dimensions for all views. Switching tabs never changes the island's footprint.
    public const double MinWidth = 440, MaxWidth = 1200, MinHeight = 190, MaxHeight = 400;
    public const double DefaultWidth = 520, DefaultHeight = 200;
    public static double MaxWidthOn(double workWidth, double scale = 1) => Math.Max(MinWidth, Math.Min(MaxWidth, Math.Floor((workWidth - 24) / scale)));

    public static (double MinWidth, double MaxWidth, double MinHeight, double MaxHeight) Limits(DeckSettings settings, DeckPage page)
        => (settings.MinimumWidth, MaxWidth, MinHeight, MaxHeight);

    public static void SetSize(DeckSettings settings, DeckPage page, double width, double height)
    {
        var (minWidth, maxWidth, minHeight, maxHeight) = Limits(settings, page);
        settings.Width = Math.Clamp(double.IsFinite(width) ? width : DefaultWidth, minWidth, maxWidth);
        settings.Height = Math.Clamp(double.IsFinite(height) ? height : DefaultHeight, minHeight, maxHeight);
    }

    public static (double Width, double Height) Size(DeckSettings settings, DeckPage page)
        => (Math.Max(settings.Width, settings.MinimumWidth), settings.Height);

    public static (double Width, double Height) Largest(DeckSettings settings) => Size(settings, DeckPage.Usage);
}

// The scale BrimDeck is drawn at (DeckSettings.PanelScale), in percent: one of Choices; any other value is the default.
public static class PanelScales
{
    public const int Default = 100;
    public static readonly IReadOnlyList<int> Choices = [100, 150];
    public static int Fit(int percent) => Choices.Contains(percent) ? percent : Default;
    public static double Factor(DeckSettings settings) => Fit(settings.PanelScale) / 100d;
}
