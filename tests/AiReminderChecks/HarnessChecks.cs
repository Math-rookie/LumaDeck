using System.IO;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json.Nodes;

namespace BrimDeck;

// No real client discovery, CLI execution, or live profile access.
internal static class HarnessChecks
{
    internal static void Run(string root)
    {
        static void Check(bool ok, string label)
        {
            if (!ok) throw new InvalidOperationException("Harness: " + label);
        }
        const string id = "dsh-plugin-lumadeck";
        var home = Path.Combine(root, "test-harness");
        var profile = Path.Combine(home, "profiles", "desktop");
        var plugin = Path.Combine(root, "Example & Co", "Integrations", "DeepSeekHarness");
        var app = Path.Combine(root, "Harness test", "DeepSeek Harness.exe");
        Directory.CreateDirectory(profile);
        var data = JsonNode.Parse("""{"dependencies":{"other":"^1.0.0"},"dsh":{"profile":{"bundles":["other"]}}}""")!;
        byte[] Current() => Encoding.UTF8.GetBytes(data.ToJsonString());
        AiCheck Snapshot() => AiHarness.Profile(Current(), profile, plugin);
        var before = Current();
        Check(!AiHarness.Profile(null, profile, plugin).CanChange, "profile not initialized");
        Check(!AiHarness.Profile("{ broken"u8.ToArray(), profile, plugin).CanChange, "invalid JSON");
        Check(!AiHarness.Profile("""{"dsh":{"profile":{"bundles":[],"bundles":[]}}}"""u8.ToArray(), profile, plugin).CanChange, "duplicate keys");
        Check(Snapshot() is { Connected: false, CanChange: true, Partial: false }, "fresh desktop");
        data["dependencies"]![id] = "link:" + Path.GetRelativePath(profile, plugin).Replace('\\', '/');
        Check(Snapshot() is { Connected: false, CanChange: true, Partial: true }, "link only");
        var bundles = data["dsh"]!["profile"]!["bundles"]!.AsArray();
        bundles.Add(id);
        Check(Snapshot() is { Connected: true, CanChange: true }, "owned relative link");
        data["dependencies"]![id] = "link:" + plugin;
        var added = Current();
        Check(Snapshot().Connected && AiHarness.UnrelatedPreserved(before, added) &&
            AiHarness.UnrelatedPreserved(added, before), "owned absolute link, other plugins retained");
        data["dsh"]!["profile"]!["option"] = 1;
        Check(!AiHarness.UnrelatedPreserved(added, Current()), "other profile options protected");
        data["dsh"]!["profile"]!.AsObject().Remove("option");
        Check(AiHarness.UnrelatedPreserved("""{"dsh":{"profile":{"bundles":[]}}}"""u8.ToArray(),
            """{"dependencies":{"dsh-plugin-lumadeck":"link:example"},"dsh":{"profile":{"bundles":["dsh-plugin-lumadeck"]}}}"""u8.ToArray()), "initial empty profile");
        data["dependencies"]![id] = "link:" + plugin + "-another";
        Check(!Snapshot().CanChange, "other installation");
        data["dependencies"]![id] = "1.2.3";
        Check(!Snapshot().CanChange, "registry dependency");
        data["dependencies"]!.AsObject().Remove(id);
        Check(!Snapshot().CanChange, "bundle without known owner");
        bundles.RemoveAt(0);
        Check(!AiHarness.UnrelatedPreserved(before, Current()), "lost bundle detected");
        bundles.Add("other");
        data["dependencies"]!["other"] = "^2.0.0";
        Check(!AiHarness.UnrelatedPreserved(before, Current()), "changed dependency detected");

        var add = AiHarness.Command(app, profile, plugin, true);
        Check(add.FileName == app && !add.UseShellExecute && add.CreateNoWindow, "no shell");
        Check(add.Environment["ELECTRON_RUN_AS_NODE"] == "1" && add.Environment["DSH_HOME"] == home &&
            !add.Environment.ContainsKey("NODE_OPTIONS"), "isolated command environment");
        Check(add.ArgumentList.Skip(2).SequenceEqual(new[] { "plugin", "--profile", "desktop", "add", plugin, "--offline", "--ignore-scripts" }), "single path argument");
        var remove = AiHarness.Command(app, profile, plugin, false);
        Check(remove.ArgumentList.Skip(2).SequenceEqual(new[] { "plugin", "--profile", "desktop", "remove", id, "--config.offline=true", "--config.ignore-scripts=true" }), "offline remove");
        bool refused = false;
        try { _ = AiHarness.Command(app, home, plugin, true); } catch (InvalidDataException) { refused = true; }
        Check(refused, "other profile refused");
        Check(AiHarness.Change(null, profile, plugin, true, root) is { CanChange: false, Partial: true } &&
            AiHarness.Change(null, profile, plugin, false, root).Partial && !Directory.EnumerateFileSystemEntries(profile).Any(), "missing client untouched");

        // Fake a tiny ASAR image in memory. It contains inert bytes, no script.
        const string path = "dsh/node_modules/@deepseek-ai/dsh-desktop-host/lib/cli.js";
        byte[] sample = "fixture"u8.ToArray();
        JsonObject entry = new()
        {
            ["offset"] = "0", ["size"] = sample.Length,
            ["integrity"] = new JsonObject { ["algorithm"] = "SHA256", ["hash"] = Convert.ToHexString(SHA256.HashData(sample)) }
        };
        foreach (var name in path.Split('/').Reverse())
            entry = new JsonObject { ["files"] = new JsonObject { [name] = entry } };
        byte[] header = Encoding.UTF8.GetBytes(entry.ToJsonString());
        string digest = Convert.ToHexString(SHA256.HashData(header));
        using var image = new MemoryStream();
        using (var writer = new BinaryWriter(image, Encoding.UTF8, leaveOpen: true))
        {
            writer.Write(4);
            writer.Write(header.Length + 8);
            writer.Write(header.Length + 4);
            writer.Write(header.Length);
            writer.Write(header);
            writer.Write(sample);
        }
        image.Position = 0;
        Check(AiHarness.CliHeader(image, digest), "signed header and CLI entry");
        image.Position = 0;
        Check(!AiHarness.CliHeader(image, "wrong digest"), "header tamper");
        image.Position = image.Length - 1;
        image.WriteByte(0);
        image.Position = 0;
        Check(!AiHarness.CliHeader(image, digest), "entry tamper");
    }
}
