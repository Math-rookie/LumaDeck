// BrimDeck Lite | adapted from BrimDeck v1.4.4 for personal use.
using System.IO;
using System.Runtime.InteropServices;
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

    private readonly AntigravityCli _antigravity = new();
    public Task<AntigravityCliResult> ReadAntigravityCliAsync(CancellationToken cancellation)
        => _antigravity.ReadAsync(cancellation);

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

