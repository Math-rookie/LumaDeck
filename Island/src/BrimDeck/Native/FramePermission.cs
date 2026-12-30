// BrimDeck Lite | adapted from BrimDeck v1.4.4 for personal use.
using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Security.Principal;
using BrimDeck.Core;

namespace BrimDeck.Native;

// Whether this user may read the frame events FrameRates reads, and the grant. Windows lets the members of its Performance Log
// Users group (S-1-5-32-559) and elevated processes start an event tracing session; adding the user to the group takes
// administrator rights, so BrimDeck starts itself elevated for that alone (a UAC prompt). The user's own SID is passed on the
// command line: a standard user's prompt asks for an administrator's password, and the elevated copy then runs as that account.
// Windows reads a user's groups at sign-in, so a user added reads frame rates from the next sign-in (SignInAgain until then).
internal enum FrameAccess { Allowed, SignInAgain, Missing }

internal static class FramePermission
{
    private static readonly SecurityIdentifier Group = new("S-1-5-32-559");

    public static FrameAccess Current()
    {
        using var identity = WindowsIdentity.GetCurrent();
        var principal = new WindowsPrincipal(identity);
        // An administrator's group is for denying only until elevated, so it counts only in an elevated BrimDeck.
        if (principal.IsInRole(WindowsBuiltInRole.Administrator) || principal.IsInRole(Group)) return FrameAccess.Allowed;
        return identity.User is { } user && Members().Contains(user) ? FrameAccess.SignInAgain : FrameAccess.Missing;
    }
    private static HashSet<SecurityIdentifier> Members()
    {
        var members = new HashSet<SecurityIdentifier>();
        if (GroupName() is not { } group) return members;
        if (NetLocalGroupGetMembers(null, group, 0, out var buffer, uint.MaxValue, out uint read, out _, IntPtr.Zero) != 0) return members;
        try
        {
            for (int i = 0; i < read; i++) members.Add(new SecurityIdentifier(Marshal.ReadIntPtr(buffer, i * IntPtr.Size)));
        }
        finally { NetApiBufferFree(buffer); }
        return members;
    }
    private static string? GroupName()
    {
        try { return Group.Translate(typeof(NTAccount)).Value.Split('\\')[^1]; }
        catch (SystemException) { return null; }
    }

    [DllImport("netapi32.dll", CharSet = CharSet.Unicode)]
    private static extern uint NetLocalGroupGetMembers(string? server, string group, uint level, out IntPtr buffer, uint most, out uint read, out uint total, IntPtr resume);
    [DllImport("netapi32.dll")] private static extern uint NetApiBufferFree(IntPtr buffer);
}
