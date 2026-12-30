// BrimDeck Lite | adapted from BrimDeck v1.4.4 for personal use.
using System.Globalization;
using System.Text.Json;

namespace BrimDeck.Core;
public enum CreditPeriod { Busy, Normal, Idle }

// When CodeAgent credits cost more or less. The busy-idle definition answers { busy_period, normal_period, idle_period }, each with
// a coefficient ("3x") and weekday_coeff and weekend_coeff: lists of { min, max, value, label }, hours of the day in China Standard
// Time from min up to max. An hour that no busy or normal list covers is idle: idle_period lists the same idle hours, and its
// description names the days off ("非工作日0-24点") that no list covers. Weekdays are Monday to Friday; public holidays are not
// known to the definition.
public sealed class CreditHours
{
    private readonly Dictionary<(CreditPeriod Period, bool Weekend), List<(double From, double To)>> _hours = [];
    private double[] _weekdayBoundaries = [], _weekendBoundaries = [];
    public IReadOnlyDictionary<CreditPeriod, double> Rates { get; }

    private CreditHours(Dictionary<CreditPeriod, double> rates) => Rates = rates;

    public static CreditHours? Parse(JsonElement root)
    {
        var rates = new Dictionary<CreditPeriod, double>();
        var result = new CreditHours(rates);
        foreach (var (field, period) in new[] { ("busy_period", CreditPeriod.Busy), ("normal_period", CreditPeriod.Normal), ("idle_period", CreditPeriod.Idle) })
        {
            var part = root.Get(field);
            if (double.TryParse(part.Get("coefficient").Text().TrimEnd('x', 'X'), NumberStyles.Float, CultureInfo.InvariantCulture, out var rate)) rates[period] = rate;
            foreach (var (list, weekend) in new[] { ("weekday_coeff", false), ("weekend_coeff", true) })
                foreach (var range in part.Get(list).Items())
                    if (range.Get("min").Number() is { } from && range.Get("max").Number() is { } to && from >= 0 && to <= 24 && from < to)
                    {
                        if (!result._hours.TryGetValue((period, weekend), out var hours)) result._hours[(period, weekend)] = hours = [];
                        hours.Add((from, to));
                    }
        }
        if (!result._hours.Keys.Any(key => key.Period == CreditPeriod.Busy)) return null;
        result._weekdayBoundaries = BuildBoundaries(result, false);
        result._weekendBoundaries = BuildBoundaries(result, true);
        return result;
    }

    private static double[] BuildBoundaries(CreditHours hours, bool weekend)
    {
        var set = new SortedSet<double> { 0 };
        foreach (var period in new[] { CreditPeriod.Busy, CreditPeriod.Normal })
            if (hours._hours.TryGetValue((period, weekend), out var ranges))
                foreach (var (from, to) in ranges)
                {
                    if (from >= 0 && from < 24) set.Add(from);
                    if (to > 0 && to < 24) set.Add(to);
                }
        return [.. set];
    }

    public IReadOnlyList<(double From, double To)> Ranges(CreditPeriod period, bool weekend) =>
        _hours.TryGetValue((period, weekend), out var hours) ? hours : [];

    public CreditPeriod At(DateTimeOffset time)
    {
        var china = time.ToOffset(TimeSpan.FromHours(8));
        return AtHour(china.DayOfWeek is DayOfWeek.Saturday or DayOfWeek.Sunday, china.TimeOfDay.TotalHours);
    }

    private CreditPeriod AtHour(bool weekend, double hour)
    {
        if (_hours.TryGetValue((CreditPeriod.Busy, weekend), out var busy))
            for (int i = 0; i < busy.Count; i++) if (hour >= busy[i].From && hour < busy[i].To) return CreditPeriod.Busy;
        if (_hours.TryGetValue((CreditPeriod.Normal, weekend), out var normal))
            for (int i = 0; i < normal.Count; i++) if (hour >= normal[i].From && hour < normal[i].To) return CreditPeriod.Normal;
        return CreditPeriod.Idle;
    }

    // The next time at which the period changes over the next eight days, jumping directly across range boundaries in O(ranges);
    // null when it never changes.
    public DateTimeOffset? NextChange(DateTimeOffset time)
    {
        var china = time.ToOffset(TimeSpan.FromHours(8));
        var now = AtHour(china.DayOfWeek is DayOfWeek.Saturday or DayOfWeek.Sunday, china.TimeOfDay.TotalHours);
        var limit = time.AddDays(8);
        var dayStart = new DateTimeOffset(china.Year, china.Month, china.Day, 0, 0, 0, china.Offset);
        for (int day = 0; day <= 8; day++)
        {
            var date = dayStart.AddDays(day);
            bool weekend = date.DayOfWeek is DayOfWeek.Saturday or DayOfWeek.Sunday;
            var boundaries = weekend ? _weekendBoundaries : _weekdayBoundaries;
            for (int i = 0; i < boundaries.Length; i++)
            {
                double h = boundaries[i];
                var candidate = date.AddHours(h);
                if (candidate <= time) continue;
                if (candidate >= limit) return null;
                if (AtHour(weekend, h) != now) return candidate;
            }
        }
        return null;
    }

    // When the given period next starts (or, while it is on, ends): (time, true) while it is on.
    public (DateTimeOffset? At, bool On) Next(CreditPeriod period, DateTimeOffset time)
    {
        bool on = At(time) == period;
        if (on) return (NextChange(time), true);
        for (var at = time; at < time.AddDays(8);)
        {
            if (NextChange(at) is not { } change) return (null, false);
            if (At(change) == period) return (change, false);
            at = change;
        }
        return (null, false);
    }
}
