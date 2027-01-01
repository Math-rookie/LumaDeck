using System.IO;

namespace BrimDeck;

// Only operate on ordinary local files. A missing file is distinct from one
// we cannot safely read, even when its parent has not been created yet.
internal static class AiFiles
{
    private const int Limit = 8 * 1024 * 1024;

    internal static void CheckPath(string path)
    {
        if (!Path.IsPathFullyQualified(path) || !char.IsAsciiLetter(path[0]) || path[1] != ':' ||
            path.AsSpan(2).Contains(':') || new DriveInfo(path[..3]).DriveType != DriveType.Fixed)
            throw new IOException();
        string current = path[..3];
        foreach (string segment in Path.GetFullPath(path)[3..].Split('\\', StringSplitOptions.RemoveEmptyEntries))
        {
            current = Path.Combine(current, segment);
            try
            {
                if ((File.GetAttributes(current) & (FileAttributes.ReparsePoint | FileAttributes.Offline)) != 0)
                    throw new IOException();
            }
            catch (FileNotFoundException) { break; }
            catch (DirectoryNotFoundException) { break; }
        }
    }

    internal static byte[]? Read(string path)
    {
        CheckPath(path);
        try
        {
            using var file = File.OpenRead(path);
            if (file.Length > Limit) throw new InvalidDataException();
            byte[] bytes = new byte[file.Length];
            file.ReadExactly(bytes);
            return bytes;
        }
        catch (FileNotFoundException) { return null; }
        catch (DirectoryNotFoundException) { return null; }
    }

    private static void Verify(string path, byte[]? expected)
    {
        var actual = Read(path);
        if ((expected == null) != (actual == null) || !expected.AsSpan().SequenceEqual(actual))
            throw new IOException();
    }

    private static void Create(string path, byte[] contents)
    {
        CheckPath(path);
        Directory.CreateDirectory(Path.GetDirectoryName(path)!);
        CheckPath(path);
        using var file = new FileStream(path, FileMode.CreateNew, FileAccess.Write, FileShare.None);
        file.Write(contents);
        file.Flush(true);
    }

    internal static void Backup(string path, byte[]? previous, string backupDir, string backupName)
    {
        Verify(path, previous);
        if (Path.GetFileName(backupName) != backupName) throw new IOException();
        string copy = Path.Combine(backupDir, backupName + (previous == null ? ".absent" : ""));
        Create(copy, previous ?? []);
        Verify(copy, previous ?? []);
    }

    internal static void Replace(string path, byte[]? previous, byte[] next, string backupDir, string backupName)
    {
        if (next.Length > Limit) throw new InvalidDataException();
        Backup(path, previous, backupDir, backupName);
        string temp = path + "." + Guid.NewGuid().ToString("N") + ".tmp";
        try
        {
            Create(temp, next);
            Verify(temp, next);
            Verify(path, previous);
            if (previous == null) File.Move(temp, path);
            else File.Replace(temp, path, null);
        }
        finally { try { File.Delete(temp); } catch (IOException) { } }
    }
}
