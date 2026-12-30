// BrimDeck Lite | adapted from BrimDeck v1.4.4 for personal use.
using System.Collections.Concurrent;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using BrimDeck.Core;
using Microsoft.Win32;

namespace BrimDeck.Native;

// What Windows knows processes and applications by. A media session names its application by an AppUserModelID the
// application may choose freely, so a process is matched by the id Windows resolves for it (MediaAppTarget.Plays) and the
// application is named by the name Windows lists it under, not by anything guessed from the id.
internal static class AppIdentity
{
    public static string ImagePath(int pid)
    {
        var handle = OpenProcess(ProcessQueryLimitedInformation, false, (uint)pid);
        if (handle == 0) return "";
        try
        {
            var path = new StringBuilder(1024); int length = path.Capacity;
            return QueryFullProcessImageName(handle, 0, path, ref length) ? path.ToString() : "";
        }
        finally { CloseHandle(handle); }
    }

    // A process's name as Process.ProcessName gives it (the executable's file name, without ".exe" only), which the saved window
    // rules and clipboard exclusions are compared with, and its executable's path, both read from the process handle. The path is
    // "" for a process that cannot be opened (it ended, or is protected); its name is then asked of Process, which lists every
    // process to find it.
    public static (string Name, string Path) NameAndPath(int pid)
    {
        string path = ImagePath(pid);
        if (path.Length > 0)
        {
            var file = System.IO.Path.GetFileName(path.AsSpan());
            return ((file.EndsWith(".exe", StringComparison.OrdinalIgnoreCase) ? file[..^4] : file).ToString(), path);
        }
        try { using var process = Process.GetProcessById(pid); return (process.ProcessName, ""); }
        catch (Exception ex) when (ex is ArgumentException or InvalidOperationException or System.ComponentModel.Win32Exception) { return ("", ""); }
    }
    private const uint ProcessQueryLimitedInformation = 0x1000, NormalDisplay = 0;
    [DllImport("kernel32.dll")] private static extern nint OpenProcess(uint access, bool inherit, uint processId);
    [DllImport("kernel32.dll")] private static extern bool CloseHandle(nint handle);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
    private static extern bool QueryFullProcessImageName(nint handle, uint flags, StringBuilder path, ref int length);
}
