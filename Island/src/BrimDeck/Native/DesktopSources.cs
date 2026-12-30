// BrimDeck Lite | adapted from BrimDeck v1.4.4 for personal use.
using System.Collections.Concurrent;
using System.Diagnostics;
using System.IO;
using System.Net.Http;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using System.Text.RegularExpressions;
using BrimDeck.Core;

namespace BrimDeck.Native;

public sealed class DesktopSources : IDesktopSources
{
    public IReadOnlyList<string?[]>? QueryDatabase(string database, string sql)
        => QueryDatabase(database, sql, 1000);

    internal IReadOnlyList<string?[]>? QueryDatabase(string database, string sql, int busyMilliseconds)
        => QueryDatabase(database, sql, busyMilliseconds, out _);

    internal IReadOnlyList<string?[]>? QueryDatabase(string database, string sql, int busyMilliseconds, out bool busy)
    {
        busy = false;
        if (!File.Exists(database)) return null;
        IntPtr db = IntPtr.Zero;
        try
        {
            int status = sqlite3_open_v2(database, out db, 1, IntPtr.Zero); // SQLITE_OPEN_READONLY
            if (status != 0) { busy = status is 5 or 6; return null; }
            sqlite3_busy_timeout(db, busyMilliseconds);
            var rows = ExecuteQuery(db, sql);
            if (rows is null) busy = (sqlite3_errcode(db) & 255) is 5 or 6; // SQLITE_BUSY or SQLITE_LOCKED
            return rows;
        }
        finally
        {
            if (db != IntPtr.Zero) sqlite3_close(db);
        }
    }

    public unsafe bool ReadBlobs(string database, string sql, Action<ReadOnlySpan<byte>> visit)
    {
        if (!File.Exists(database)) return false;
        IntPtr db = IntPtr.Zero, statement = IntPtr.Zero;
        try
        {
            if (sqlite3_open_v2(database, out db, 1, IntPtr.Zero) != 0) return false;
            sqlite3_busy_timeout(db, 1000);
            if (sqlite3_prepare_v2(db, sql, -1, out statement, IntPtr.Zero) != 0 || sqlite3_column_count(statement) != 1) return false;
            int step;
            while ((step = sqlite3_step(statement)) == 100)
            {
                // SQLite owns this buffer until the next step. Consume it synchronously:
                // converting a whole conversation to hex and then UTF-16 took four times its size.
                var data = sqlite3_column_blob(statement, 0);
                int bytes = sqlite3_column_bytes(statement, 0);
                if (bytes > 0 && data == IntPtr.Zero) return false;
                visit(new ReadOnlySpan<byte>(data.ToPointer(), bytes));
            }
            return step == 101;
        }
        finally
        {
            if (statement != IntPtr.Zero) sqlite3_finalize(statement);
            if (db != IntPtr.Zero) sqlite3_close(db);
        }
    }
    private static List<string?[]>? ExecuteQuery(IntPtr db, string sql)
    {
        IntPtr statement = IntPtr.Zero;
        try
        {
            if (sqlite3_prepare_v2(db, sql, -1, out statement, IntPtr.Zero) != 0) return null;
            var rows = new List<string?[]>();
            int columns = sqlite3_column_count(statement), step;
            while ((step = sqlite3_step(statement)) == 100) // SQLITE_ROW
            {
                var row = new string?[columns];
                for (int i = 0; i < columns; i++) row[i] = Marshal.PtrToStringUTF8(sqlite3_column_text(statement, i));
                rows.Add(row);
            }
            return step == 101 ? rows : null; // SQLITE_DONE
        }
        finally
        {
            if (statement != IntPtr.Zero) sqlite3_finalize(statement);
        }
    }

    // Discovery reads the service files of the language servers and agy hubs, otherwise asks WMI for the language servers'
    // command lines. Its result is kept for as long as that process lives and still listens on the same ports, so each refresh
    private (int Id, DateTime Started, IReadOnlyList<LocalEndpoint> Endpoints)[] _antigravity = [];
    public bool AntigravityUnreadable { get; private set; }

    public async Task<IReadOnlyList<LocalEndpoint>> FindAntigravityAsync(CancellationToken cancellation)
    {
        AntigravityUnreadable = false;
        var listeners = TcpListeners.Read();
        bool languageServer = false, agy = false;
        ProcessSnapshot.ForEach((name, id, parent) =>
        {
            if (IsLanguageServer(name)) languageServer = true;
            else if (IsAgy(name)) agy = true;
        });
        var windows = await FindWindowsAntigravityAsync(listeners, languageServer, agy, cancellation);

        return windows;
    }

    private async Task<IReadOnlyList<LocalEndpoint>> FindWindowsAntigravityAsync(List<TcpListeners.Listener> listeners, bool languageServer, bool agy, CancellationToken cancellation)
    {
        var known = _antigravity.Where(p => Alive(p.Id, p.Started) &&
            p.Endpoints.All(e => listeners.Any(l => l.ProcessId == p.Id && l.Port == e.Port))).ToArray();
        if (known.Length > 0 && known.Length == _antigravity.Length) return known.SelectMany(p => p.Endpoints).ToList();
        // No language server and no agy running (neither the Antigravity app nor Antigravity IDE runs): nothing to look for.
        if (!languageServer && !agy) { _antigravity = []; return []; }
        var found = FromServiceFiles(listeners);
        // The command lines are asked for only for a language server: an agy hub always writes its service file, and a user who
        // runs the agy CLI in a terminal (no hub) would otherwise cost a WMI query on every refresh.
        if (found.Count == 0 && languageServer)
        {
            // A WMI query has no timeout of its own; a stalled service must not hold the refresh.
            var processes = await Task.Run(FindAntigravityProcesses, cancellation).WaitAsync(TimeSpan.FromSeconds(15), cancellation);
            foreach (var (pid, command) in processes)
            {
                var match = Regex.Match(command, "--csrf_token(?:=|\\s+)\"?([^\\s\"]+)");
                // WMI returns no command line for a process that runs as administrator when BrimDeck does not.
                if (!match.Success) { AntigravityUnreadable |= command.Length == 0; continue; }
                if (StartTime(pid) is not { } started) continue;
                var endpoints = listeners.Where(l => l.ProcessId == pid).Select(l => l.Port).Distinct()
                    .SelectMany(port => new LocalEndpoint[] { new(port, "https", match.Groups[1].Value), new(port, "http", match.Groups[1].Value) }).ToList();
                if (endpoints.Count > 0) found.Add((pid, started, endpoints));
            }
        }
        _antigravity = [.. found];
        return found.SelectMany(p => p.Endpoints).ToList();
    }

    // The Antigravity app runs language_server_*.exe. Antigravity IDE, a separate product (seen with 1.107.0), starts the agy CLI
    // as its hub ("agy.exe --hub --csrf_token=…"), which writes the same hub_<port>.json service file and answers the same requests.
    private static bool IsLanguageServer(ReadOnlySpan<char> file) => file.Contains("language_server", StringComparison.OrdinalIgnoreCase);
    private static bool IsAgy(ReadOnlySpan<char> file) => file.Equals("agy.exe", StringComparison.OrdinalIgnoreCase);

    // A service file is used while its process is a language server or an agy hub listening on the ports it names; the files of
    // servers that have ended stay behind.
    private static List<(int Id, DateTime Started, IReadOnlyList<LocalEndpoint> Endpoints)> FromServiceFiles(List<TcpListeners.Listener> listeners)
    {
        var found = new List<(int, DateTime, IReadOnlyList<LocalEndpoint>)>();
        var folder = AntigravityUsage.DaemonFolder(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile));
        foreach (var server in AntigravityUsage.ReadLanguageServers(folder).GroupBy(s => s.ProcessId))
        {
            int pid = server.Key;
            var endpoints = server.SelectMany(s => new LocalEndpoint[] { new(s.HttpsPort, "https", s.Token), new(s.HttpPort, "http", s.Token) })
                .Where(e => e.Port > 0 && listeners.Any(l => l.ProcessId == pid && l.Port == e.Port)).Distinct().ToList();
            if (endpoints.Count == 0 || Path.GetFileName(AppIdentity.ImagePath(pid)) is var image && !IsLanguageServer(image) && !IsAgy(image)
                || StartTime(pid) is not { } started) continue;
            found.Add((pid, started, endpoints));
        }
        return found;
    }
    private static DateTime? StartTime(int pid)
    {
        try { using var process = Process.GetProcessById(pid); return process.StartTime; }
        catch (Exception ex) when (ex is ArgumentException or InvalidOperationException or System.ComponentModel.Win32Exception) { return null; }
    }
    private static bool Alive(int pid, DateTime started) => StartTime(pid) == started;

    private static List<(int Id, string Command)> FindAntigravityProcesses()
    {
        // WMI reads only the matching local process metadata; credentials never leave this method's result in memory.
        var processes = new List<(int Id, string Command)>();
        var locatorType = Type.GetTypeFromProgID("WbemScripting.SWbemLocator");
        if (locatorType is null) return processes;
        dynamic locator = Activator.CreateInstance(locatorType)!;
        dynamic? service = null, rows = null;
        try
        {
            service = locator.ConnectServer(".", "root\\cimv2");
            rows = service.ExecQuery("SELECT ProcessId, CommandLine, ExecutablePath FROM Win32_Process WHERE Name LIKE '%language_server%'");
            foreach (dynamic row in rows)
            {
                try
                {
                    int pid = Convert.ToInt32(WmiProperty(row, "ProcessId"));
                    // The process handle still gives the path of a process that runs as administrator, which WMI leaves empty.
                    string path = WmiProperty(row, "ExecutablePath") as string is { Length: > 0 } listed ? listed : AppIdentity.ImagePath(pid);
                    string command = WmiProperty(row, "CommandLine") as string ?? "";
                    if (path.Contains("antigravity", StringComparison.OrdinalIgnoreCase)) processes.Add((pid, command));
                }
                finally { Marshal.FinalReleaseComObject(row); }
            }
        }
        finally
        {
            if (rows is not null) Marshal.FinalReleaseComObject(rows);
            if (service is not null) Marshal.FinalReleaseComObject(service);
            Marshal.FinalReleaseComObject(locator);
        }
        return processes;
    }

    private static object? WmiProperty(object row, string name)
    {
        // Use named SWbemPropertySet access. Dynamic property access on SWbemObject
        // failed after the first query in repeated-refresh testing (0x80004005).
        dynamic? properties = null, property = null;
        try
        {
            properties = ((dynamic)row).Properties_;
            property = properties.Item(name);
            return property.Value;
        }
        finally
        {
            if (property is not null) Marshal.FinalReleaseComObject(property);
            if (properties is not null) Marshal.FinalReleaseComObject(properties);
        }
    }

    [DllImport("winsqlite3", CallingConvention = CallingConvention.Cdecl)] private static extern int sqlite3_errcode(IntPtr db);
    [DllImport("winsqlite3", CallingConvention = CallingConvention.Cdecl)] private static extern int sqlite3_open_v2([MarshalAs(UnmanagedType.LPUTF8Str)] string path, out IntPtr db, int flags, IntPtr vfs);
    [DllImport("winsqlite3", CallingConvention = CallingConvention.Cdecl)] private static extern int sqlite3_prepare_v2(IntPtr db, [MarshalAs(UnmanagedType.LPUTF8Str)] string sql, int length, out IntPtr statement, IntPtr tail);
    [DllImport("winsqlite3", CallingConvention = CallingConvention.Cdecl)] private static extern int sqlite3_step(IntPtr statement);
    [DllImport("winsqlite3", CallingConvention = CallingConvention.Cdecl)] private static extern IntPtr sqlite3_column_text(IntPtr statement, int column);
    [DllImport("winsqlite3", CallingConvention = CallingConvention.Cdecl)] private static extern IntPtr sqlite3_column_blob(IntPtr statement, int column);
    [DllImport("winsqlite3", CallingConvention = CallingConvention.Cdecl)] private static extern int sqlite3_column_bytes(IntPtr statement, int column);
    [DllImport("winsqlite3", CallingConvention = CallingConvention.Cdecl)] private static extern int sqlite3_finalize(IntPtr statement);
    [DllImport("winsqlite3", CallingConvention = CallingConvention.Cdecl)] private static extern int sqlite3_close(IntPtr db);
    [DllImport("winsqlite3", CallingConvention = CallingConvention.Cdecl)] private static extern int sqlite3_busy_timeout(IntPtr db, int milliseconds);
    [DllImport("winsqlite3", CallingConvention = CallingConvention.Cdecl)] private static extern int sqlite3_column_count(IntPtr statement);
}

