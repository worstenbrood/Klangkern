using System.Text.Json.Nodes;

namespace Klangkern.Api.Streaming;

/// <summary>Builds a delta between two snapshots with the same channel layout.</summary>
internal static class StatusDelta
{
    public static JsonObject? Create(JsonObject? previous, JsonObject current)
    {
        if (previous is null) return current;
        var before = previous["channels"] as JsonArray;
        var after = current["channels"] as JsonArray;
        if (before?.Count != after?.Count || !JsonNode.DeepEquals(previous["deviceProfile"], current["deviceProfile"]))
            return current;

        var delta = ChangedFields(previous, current, skipChannels: true);
        var channels = new JsonArray();
        if (after is not null && before is not null)
        {
            for (var index = 0; index < after.Count; index++)
            {
                var previousChannel = before[index]!.AsObject();
                var channel = after[index]!.AsObject();
                if (!JsonNode.DeepEquals(previousChannel["id"], channel["id"])) return current;
                var changes = ChangedFields(previousChannel, channel);
                if (changes.Count == 0) continue;
                changes["id"] = channel["id"]!.DeepClone();
                channels.Add(changes);
            }
        }

        if (delta.Count == 0 && channels.Count == 0) return null;
        var message = new JsonObject { ["delta"] = delta };
        if (channels.Count > 0) message["channelChanges"] = channels;
        return message;
    }

    private static JsonObject ChangedFields(JsonObject previous, JsonObject current, bool skipChannels = false)
    {
        var changes = new JsonObject();
        foreach (var (key, value) in current)
            if ((!skipChannels || key != "channels") && !JsonNode.DeepEquals(previous[key], value))
                changes[key] = value?.DeepClone();
        return changes;
    }
}
