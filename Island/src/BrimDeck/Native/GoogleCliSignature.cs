using System.IO;
using System.Runtime.InteropServices;
using System.Security.Cryptography.X509Certificates;
using Microsoft.Win32.SafeHandles;

namespace BrimDeck.Native;

// agy.exe is large. Recheck Authenticode when the open file has changed, not on every sync.
internal sealed class GoogleCliSignature
{
    private sealed record Stamp(string Path, long Size, long Created, long Written, long Changed);
    private Stamp? _trusted;

    public bool IsTrusted(FileStream file)
    {
        Stamp? stamp = GetFileInformationByHandleEx(file.SafeFileHandle, 0 /* FileBasicInfo */, out var info,
            Marshal.SizeOf<BasicInfo>()) ? new(file.Name, file.Length, info.Created, info.Written, info.Changed) : null;
        if (stamp is not null && stamp == _trusted) return true;
        if (!Verify(file)) return false;
        _trusted = stamp;
        return true;
    }

    internal static unsafe bool Verify(FileStream file, string publisher = "Google LLC")
    {
        // WINTRUST_ACTION_GENERIC_VERIFY_V2. Validate the file and check the publisher on that same signature.
        var action = new Guid("00AAC56B-CD44-11D0-8CC2-00C04FC295EE");
        fixed (char* path = file.Name)
        {
            var input = new TrustFile { Size = sizeof(TrustFile), Path = (nint)path, Handle = file.SafeFileHandle.DangerousGetHandle() };
            var trust = new TrustData
            {
                Size = sizeof(TrustData), UI = 2 /* none */, Choice = 1 /* file */, File = (nint)(&input),
                Action = 1 /* verify */, Flags = 0x1000 /* cache-only URL retrieval */
            };
            try
            {
                if (WinVerifyTrust(-1, ref action, ref trust) != 0 || trust.State == 0) return false;
                nint data = WTHelperProvDataFromStateData(trust.State);
                if (data == 0) return false;
                nint signer = WTHelperGetProvSignerFromChain(data, 0, false, 0);
                if (signer == 0) return false;
                ProviderCert* cert = WTHelperGetProvCertFromChain(signer, 0);
                if (cert == null || cert->Context == 0) return false;
                using var leaf = new X509Certificate2(cert->Context);
                return leaf.GetNameInfo(X509NameType.SimpleName, false) == publisher;
            }
            finally
            {
                trust.Action = 2; // WTD_STATEACTION_CLOSE
                WinVerifyTrust(-1, ref action, ref trust);
                GC.KeepAlive(file);
            }
        }
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct BasicInfo { public long Created, Accessed, Written, Changed; public uint Attributes; }
    [StructLayout(LayoutKind.Sequential)]
    private struct TrustFile { public int Size; public nint Path, Handle, Subject; }
    [StructLayout(LayoutKind.Sequential)]
    private struct TrustData
    {
        public int Size;
        public nint PolicyCallback, SipClient;
        public int UI, Revocation, Choice;
        public nint File;
        public int Action;
        public nint State, Url;
        public int Flags, Context;
        public nint SignatureSettings;
    }
    // Only the first two fields of CRYPT_PROVIDER_CERT are accessed.
    [StructLayout(LayoutKind.Sequential)]
    private struct ProviderCert { public int Size; public nint Context; }

    [DllImport("kernel32.dll")]
    private static extern bool GetFileInformationByHandleEx(SafeFileHandle handle, int kind, out BasicInfo info, int size);
    [DllImport("wintrust.dll", ExactSpelling = true)]
    private static extern int WinVerifyTrust(nint window, ref Guid action, ref TrustData data);
    [DllImport("wintrust.dll", ExactSpelling = true)]
    private static extern nint WTHelperProvDataFromStateData(nint state);
    [DllImport("wintrust.dll", ExactSpelling = true)]
    private static extern nint WTHelperGetProvSignerFromChain(nint data, uint index, bool counter, uint counterIndex);
    [DllImport("wintrust.dll", ExactSpelling = true)]
    private static extern unsafe ProviderCert* WTHelperGetProvCertFromChain(nint signer, uint index);
}
