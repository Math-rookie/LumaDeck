// BrimDeck Lite | adapted from BrimDeck v1.4.4 for personal use.
namespace BrimDeck;
internal static class Program
{
    [System.STAThread]
    public static void Main()
    {
        var app = new App();
        app.InitializeComponent();
        app.Run();
    }
}