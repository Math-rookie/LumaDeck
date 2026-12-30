// BrimDeck Lite | adapted from BrimDeck v1.4.4 for personal use.
using System.Runtime.InteropServices;
namespace BrimDeck.Native;
internal static class SessionLock
{
    // Whether this session's lock screen is up (WTSSessionInfoEx's session flags), or null when Windows does not say. Also asked
    // by DisplayPower.
    internal static bool? SessionLocked()
    {
        const int SessionInfoEx = 25, Level1 = 1, LockedFlag = 0, UnlockedFlag = 1;
        const uint CurrentSession = uint.MaxValue;
        if (!WTSQuerySessionInformationW(IntPtr.Zero, CurrentSession, SessionInfoEx, out var buffer, out int bytes)) return null;
        try
        {
            // WTSINFOEXW: the level, then (8-byte aligned) the session id, its connect state and its flags.
            if (bytes < 20 || Marshal.ReadInt32(buffer) != Level1) return null;
            return Marshal.ReadInt32(buffer, 16) switch { LockedFlag => true, UnlockedFlag => false, _ => null };
        }
        finally { WTSFreeMemory(buffer); }
    }
    [DllImport("wtsapi32", SetLastError = true)]
    private static extern bool WTSQuerySessionInformationW(IntPtr server, uint session, int infoClass, out IntPtr buffer, out int bytes);
    [DllImport("wtsapi32")] private static extern void WTSFreeMemory(IntPtr memory);
}
