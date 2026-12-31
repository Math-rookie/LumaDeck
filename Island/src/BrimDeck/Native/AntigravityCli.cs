using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Text;
using BrimDeck.Core;

namespace BrimDeck.Native;

// Only the official non-interactive commands. Neither command line nor diagnostic output is logged.
internal sealed class AntigravityCli
{
    private readonly GoogleCliSignature _signature = new();

    public async Task<AntigravityCliResult> ReadAsync(CancellationToken cancellation)
    {
        using var timeout = CancellationTokenSource.CreateLinkedTokenSource(cancellation);
        timeout.CancelAfter(TimeSpan.FromSeconds(20));
        var ct = timeout.Token;
        try
        {
            ct.ThrowIfCancellationRequested();
            bool found = false;
            foreach (string path in Candidates())
            {
                ct.ThrowIfCancellationRequested();
                if (!File.Exists(path)) continue;
                found = true;
                // Keep this file read-only through verification and both launches. An update between
                // refreshes invalidates the signature cache; no PATH lookup is left to CreateProcess.
                using var file = File.OpenRead(path);
                if (!_signature.IsTrusted(file)) continue;
                var status = await RunAsync(path, "login", "--status", ct).ConfigureAwait(false);
                ct.ThrowIfCancellationRequested();
                if (status.Exit != 0)
                {
                    if (AntigravityUsage.LooksLikeNetworkError(status.Error) || AntigravityUsage.LooksLikeNetworkError(status.Output))
                        return new(AntigravityCliStatus.NetworkUnavailable);
                    return new(status.Exit == 1 ? AntigravityCliStatus.AuthRequired : AntigravityCliStatus.Failed);
                }
                var usage = await RunAsync(path, "usage", "--json", ct).ConfigureAwait(false);
                ct.ThrowIfCancellationRequested();
                return AntigravityUsage.ClassifyCliOutput(usage.Exit, usage.Output, usage.Error);
            }
            ct.ThrowIfCancellationRequested();
            return new(found ? AntigravityCliStatus.Failed : AntigravityCliStatus.NotInstalled);
        }
        catch (OperationCanceledException) when (!cancellation.IsCancellationRequested)
        {
            return new(AntigravityCliStatus.TimedOut);
        }
        catch (Exception e) when (e is Win32Exception or IOException or UnauthorizedAccessException or InvalidOperationException)
        {
            cancellation.ThrowIfCancellationRequested();
            return new(AntigravityCliStatus.Failed);
        }
    }

    private static IEnumerable<string> Candidates()
    {
        string local = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        if (local.Length > 0) yield return Path.Combine(local, "agy", "bin", "agy.exe");
        foreach (string part in (Environment.GetEnvironmentVariable("PATH") ?? "").Split(Path.PathSeparator))
        {
            string folder = part.Trim().Trim('"');
            // Ignore empty, relative and network paths. Never execute a cmd shim or search the working directory.
            if (!Path.IsPathFullyQualified(folder) || !char.IsAsciiLetter(folder[0]) || folder[1] != ':' ||
                new DriveInfo(folder[..3]).DriveType != DriveType.Fixed) continue;
            yield return Path.Combine(folder, "agy.exe");
        }
    }

    private static async Task<(int Exit, string Output, string Error)> RunAsync(
        string path, string command, string flag, CancellationToken ct)
    {
        ct.ThrowIfCancellationRequested();
        using var process = new Process
        {
            StartInfo = new ProcessStartInfo(path)
            {
                ArgumentList = { command, flag },
                WorkingDirectory = Path.GetDirectoryName(path)!,
                UseShellExecute = false, CreateNoWindow = true,
                RedirectStandardInput = true, RedirectStandardOutput = true, RedirectStandardError = true,
                StandardOutputEncoding = Encoding.UTF8, StandardErrorEncoding = Encoding.UTF8
            }
        };
        if (!process.Start()) throw new InvalidOperationException();
        try
        {
            process.StandardInput.Close();
            var stdout = process.StandardOutput.ReadToEndAsync(ct);
            var stderr = process.StandardError.ReadToEndAsync(ct);
            // Drain both pipes concurrently. A stuck child may keep a pipe open after the main process exits.
            await Task.WhenAll(process.WaitForExitAsync(ct), stdout, stderr).WaitAsync(ct).ConfigureAwait(false);
            return (process.ExitCode, await stdout.ConfigureAwait(false), await stderr.ConfigureAwait(false));
        }
        finally
        {
            try { if (!process.HasExited) process.Kill(entireProcessTree: true); }
            catch (Exception e) when (e is InvalidOperationException or Win32Exception or AggregateException) { }
        }
    }
}
