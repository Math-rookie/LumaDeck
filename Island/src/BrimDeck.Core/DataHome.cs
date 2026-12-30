// BrimDeck Lite | adapted from BrimDeck v1.4.4 for personal use.
namespace BrimDeck.Core;
public enum DataPart { Themes }
public static class DataHome
{
    public static string Root {get; private set;} = Path.GetFullPath(Path.Combine(AppContext.BaseDirectory, "..", "LumaDeck.data", "Island"));
    public static string Default => Root;
    public static string Folder(DataPart part) => Root;
    public static void UseDefault(string folder) => Root = folder;
}
