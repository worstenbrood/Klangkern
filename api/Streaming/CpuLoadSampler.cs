using System.Diagnostics;
using System.Globalization;

namespace Klangkern.Api.Streaming;

/// <summary>Samples aggregate Linux CPU usage from the change in scheduler counters.</summary>
internal sealed class CpuLoadSampler
{
    private const string StatisticsPath = "/proc/stat";
    private const int CounterCount = 8; // Guest times are already included in user and nice.
    private const int IdleIndex = 3;
    private const int IoWaitIndex = 4;
    private static readonly TimeSpan SampleInterval = TimeSpan.FromSeconds(1);

    private long? lastAttempt;
    private (ulong Total, ulong Idle)? previous;
    private double? load;

    public async Task<double?> SampleAsync(CancellationToken token)
    {
        var now = Stopwatch.GetTimestamp();
        if (lastAttempt is long last && Stopwatch.GetElapsedTime(last, now) < SampleInterval)
            return load;
        lastAttempt = now;

        var current = await ReadCountersAsync(token);
        load = null;
        if (current is { } next && previous is { } prior
            && next.Total > prior.Total && next.Idle >= prior.Idle)
        {
            var elapsed = next.Total - prior.Total;
            var idle = Math.Min(next.Idle - prior.Idle, elapsed);
            load = 100.0 * (elapsed - idle) / elapsed;
        }

        previous = current;
        return load;
    }

    private static async Task<(ulong Total, ulong Idle)?> ReadCountersAsync(CancellationToken token)
    {
        try
        {
            using var reader = File.OpenText(StatisticsPath);
            var line = await reader.ReadLineAsync(token);
            var fields = line?.Split(' ', StringSplitOptions.RemoveEmptyEntries);
            if (fields is null || fields.Length <= CounterCount || fields[0] != "cpu")
                return null;

            ulong total = 0;
            ulong idle = 0;
            for (var index = 0; index < CounterCount; index++)
            {
                if (!ulong.TryParse(fields[index + 1], NumberStyles.None, CultureInfo.InvariantCulture, out var value))
                    return null;

                total += value;
                if (index is IdleIndex or IoWaitIndex)
                    idle += value;
            }

            return (total, idle);
        }
        catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
        {
            return null;
        }
    }
}
