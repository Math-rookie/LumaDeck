using System.Globalization;
using BrimDeck.Core;

namespace UsageChecks;

internal static class ImmersionChecks
{
    public static void Run()
    {
        int checks = 0;
        void Check(bool result, string label)
        {
            if (!result) throw new InvalidOperationException("Island immersion: " + label);
            checks++;
        }

        var session = new IslandImmersion();
        var settings = new DeckSettings
        {
            Style = CompactStyle.Capsule, LineLength = 56, LineThickness = 4, LineTop = 3,
            FullscreenRules = [new FullscreenRule("Custom") { Maximized = WindowBehavior.PassThrough }]
        };
        WindowBehavior Rule(ScreenContext local, ScreenContext? behind = null) =>
            session.Resolve(settings, local, "Custom", null, behind);
        string? Indicator() => session.Indicator(settings, 0x8E, 0x8E, 0x93);

        // An app with no native caption, IsZoomed and the whole screen as its
        // client rect. The parent has the extra NonRudeHWND/style information.
        var local = ScreenPolicy.Classify(exclusive: false, coversMonitor: true, hasCaption: false, maximized: true);
        Check(local == ScreenContext.Borderless && Rule(local) == WindowBehavior.Hide, "baseline when no host rule is active");
        Check(Indicator() is null, "no report before activation");
        Check(session.Update("immersion maximized") && Rule(local) == WindowBehavior.Line, "owner's maximized classification wins");
        Check(Indicator() == "indicator 56 4 8E8E93\n" && Indicator() is null, "initial indicator and deduplication");
        Check(!session.Update("immersion normal") && Rule(ScreenContext.Desktop) == WindowBehavior.Line, "restoring does not replay expansion");
        Check(Rule(ScreenContext.BackgroundFullscreen, ScreenContext.Borderless) == WindowBehavior.Line, "background window cannot suppress the line");
        Check(Rule(ScreenContext.BackgroundFullscreen, ScreenContext.Maximized) == WindowBehavior.Line, "background rule cannot change the interaction");
        Check(!session.Update("immersion off trailing") && !session.Update("preferences 9 0") && Rule(local) == WindowBehavior.Line, "ignore unrelated or malformed messages");
        var culture = CultureInfo.CurrentCulture;
        try
        {
            var comma = (CultureInfo)CultureInfo.InvariantCulture.Clone();
            comma.NumberFormat.NumberDecimalSeparator = ",";
            CultureInfo.CurrentCulture = comma;
            settings.LineThickness = 3.5;
            Check(Indicator() == "indicator 56 3.5 8E8E93\n", "invariant DIP thickness");
            settings.LineLength = 85;
            Check(Indicator() == "indicator 85 3.5 8E8E93\n", "length change");
            Check(session.Indicator(settings, 1, 0, 255) == "indicator 85 3.5 0100FF\n", "theme change and zero padding");
        }
        finally { CultureInfo.CurrentCulture = culture; }

        Check(session.Update("immersion fullscreen") && Rule(ScreenContext.Maximized) == WindowBehavior.Hide, "fullscreen hides even over a custom rule");
        Check(session.Update("immersion normal") && Rule(ScreenContext.Exclusive) == WindowBehavior.Line, "host leaves fullscreen before WPF poll");
        Check(session.Update("immersion off") && Rule(ScreenContext.Maximized) == WindowBehavior.PassThrough && Rule(local) == WindowBehavior.Hide, "off restores saved rules");
        Check(Indicator() is null && session.Update("immersion normal") && Indicator() == "indicator 85 3.5 8E8E93\n", "new activation sends the current style");
        Check(settings.Style == CompactStyle.Capsule && settings.LineTop == 3 && settings.FullscreenRules.Count == 1, "settings survive all transitions");
        var zone = CollapsedHover.Zone(CompactStyle.Line, new DipRect(100, 3, 56, 4), 0);
        Check(zone == new DipRect(92, 0, 72, 9), "pointer can reach the original line from the monitor edge");
        Console.WriteLine($"PASS  {checks} island immersion checks. Synthetic context and style values only.");
    }
}
