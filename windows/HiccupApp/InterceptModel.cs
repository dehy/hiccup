// SPDX-License-Identifier: AGPL-3.0-or-later

using System.Collections.ObjectModel;
using System.ComponentModel;
using uniffi.hiccup_control;
using uniffi.hiccup_ffi;

namespace HiccupApp;

/// One held message, with its cells as text. `Waiting` counts on from when
/// the queue was listed; `Tick` tells the list it moved.
public sealed class PendingRow(PendingSummary s, DateTime listedAt) : INotifyPropertyChanged
{
    public PendingSummary Summary { get; } = s;
    public string Id => Summary.Id.ToString();
    public string Direction => Summary.Direction;
    public string Method => Summary.Method;
    public string Host => HistoryModel.HostOf(Summary.Upstream);
    public string Target => HistoryModel.PathOf(Summary.Target);
    public string Status => Summary.Status?.ToString() ?? "";
    public string Waiting => $"{(int)(Summary.AgeMs / 1000.0 + (DateTime.UtcNow - listedAt).TotalSeconds)} s";

    public event PropertyChangedEventHandler? PropertyChanged;
    public void Tick() => PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(nameof(Waiting)));
}

/// The intercept queue: what to hold, what is held, and the message being
/// edited. Kept up to date by `intercept.pending` and `intercept.resolved`,
/// so a forward from the CLI shows here too. Used on the UI thread.
public sealed class InterceptModel(Hiccup hiccup)
{
    // The rules bar: one set of rules for both directions, as the CLI's
    // `intercept on` gives them.
    public bool Requests { get; set; }
    public bool Responses { get; set; }
    public string Hosts { get; set; } = "";
    public string Methods { get; set; } = "";
    public string Path { get; set; } = "";
    public bool InScope { get; set; }
    /// Seconds; empty: forever.
    public string Timeout { get; set; } = "";
    public bool DropOnTimeout { get; set; }

    public ObservableCollection<PendingRow> Items { get; } = [];
    /// The held message shown, and its bytes as edited.
    public PendingItem? Selected { get; private set; }
    public byte[]? Edited { get; set; }
    /// Keep Content-Length to the body's length while editing (opt-in,
    /// ADR 0003).
    public bool FixContentLength { get; set; }
    /// Why the last action failed, if it did.
    public string? Notice { get; private set; }
    /// The rules were read from the core: show them.
    public event Action? RulesChanged;
    /// The queue, the selection or the notice changed.
    public event Action? Changed;

    /// The item last asked for: a late answer for another one is ignored.
    private ulong? wanted;
    private bool refreshing;
    private bool refreshAgain;

    /// Reads the settings and the queue.
    public async Task Load()
    {
        try
        {
            Show((await hiccup.InterceptStatus()).Settings);
        }
        catch (HiccupException e)
        {
            Notice = Describe(e);
        }
        await Refresh();
    }

    /// Lists the queue again (an item was held or resolved). Rows still held
    /// stay, so the list keeps its selection. Calls that arrive while one
    /// runs are folded into one more.
    public async Task Refresh()
    {
        if (refreshing)
        {
            refreshAgain = true;
            return;
        }
        refreshing = true;
        try
        {
            do
            {
                refreshAgain = false;
                var list = await hiccup.InterceptList();
                var held = list.Select(s => s.Id).ToHashSet();
                for (var i = Items.Count - 1; i >= 0; i--)
                    if (!held.Contains(Items[i].Summary.Id)) Items.RemoveAt(i);
                var shown = Items.Select(r => r.Summary.Id).ToHashSet();
                var now = DateTime.UtcNow;
                foreach (var s in list.Where(s => !shown.Contains(s.Id))) Items.Add(new PendingRow(s, now));
                if (Selected is { } item && !held.Contains(item.Summary.Id))
                {
                    Selected = null;
                    Edited = null;
                }
            } while (refreshAgain);
        }
        catch (HiccupException e)
        {
            Notice = Describe(e);
        }
        finally
        {
            refreshing = false;
        }
        Changed?.Invoke();
    }

    /// Sends the rules bar to the core. Turning a direction off forwards
    /// what it held.
    public async Task Apply()
    {
        static string[] List(string s) =>
            s.Split(',', StringSplitOptions.TrimEntries | StringSplitOptions.RemoveEmptyEntries);
        ulong? timeoutMs = null;
        var timeout = Timeout.Trim();
        if (timeout.Length > 0)
        {
            // Fractional seconds, as the CLI takes them; capped well below ulong's range.
            if (!double.TryParse(timeout, System.Globalization.NumberStyles.Float,
                    System.Globalization.CultureInfo.InvariantCulture, out var secs)
                || !double.IsFinite(secs) || secs <= 0 || secs > 1e9)
            {
                Notice = "Timeout: a positive number of seconds, or empty for none";
                Changed?.Invoke();
                return;
            }
            timeoutMs = Math.Max(1, (ulong)Math.Round(secs * 1000));
        }
        var path = Path.Trim();
        var on = new InterceptRulesParams(
            Hosts: List(Hosts),
            Methods: List(Methods).Select(m => m.ToUpperInvariant()).ToArray(),
            Path: path.Length == 0 ? null : path,
            InScope: InScope);
        var settings = new InterceptSettingsParams(
            Requests: Requests ? on : null,
            Responses: Responses ? on : null,
            TimeoutMs: timeoutMs,
            OnTimeout: DropOnTimeout ? "drop" : "forward");
        try
        {
            Show((await hiccup.InterceptSet(settings)).Settings);
            Notice = null;
        }
        catch (HiccupException e)
        {
            Notice = Describe(e);
        }
        await Refresh();
    }

    /// Shows the item `id`, or none. Nothing is actionable until it is.
    public async Task Select(ulong? id)
    {
        if (id is not null && Selected?.Summary.Id == id) return;
        wanted = id;
        Selected = null;
        Edited = null;
        if (id is not { } want) return;
        try
        {
            var item = await hiccup.InterceptShow(want);
            if (wanted != want) return;
            Selected = item;
            Edited = item.Raw;
        }
        catch (HiccupException e)
        {
            if (wanted != want) return;
            Notice = Describe(e);
            Changed?.Invoke();
        }
    }

    /// `raw` with its Content-Length right, if asked.
    public byte[] Fixed(byte[] raw)
    {
        if (!FixContentLength || Selected is not { } item) return raw;
        return HiccupFfiMethods.UpdateContentLength(raw, KindOf(item.Summary));
    }

    /// Forwards the message shown: as edited, if it was.
    public async Task Forward()
    {
        if (Selected is not { } item) return;
        var raw = Edited is { } e && !e.AsSpan().SequenceEqual(item.Raw) ? e : null;
        await Act(() => hiccup.InterceptForward(new ForwardParams(item.Summary.Id, raw)));
    }

    public async Task Drop()
    {
        if (Selected is not { } item) return;
        await Act(() => hiccup.InterceptDrop(item.Summary.Id));
    }

    public async Task ForwardAll() => await Act(async () => await hiccup.InterceptForwardAll());

    public static MessageKind KindOf(PendingSummary s) =>
        s.Direction == "response" ? MessageKind.Response : MessageKind.Request;

    /// The rules bar from the core's settings. Both directions share one set
    /// of rules here; the requests' win when the CLI set them apart.
    private void Show(InterceptSettingsParams settings)
    {
        var on = settings.Requests ?? settings.Responses;
        Requests = settings.Requests is not null;
        Responses = settings.Responses is not null;
        Hosts = string.Join(", ", on?.Hosts ?? []);
        Methods = string.Join(", ", on?.Methods ?? []);
        Path = on?.Path ?? "";
        InScope = on?.InScope ?? false;
        Timeout = settings.TimeoutMs is { } ms
            ? (ms / 1000.0).ToString(System.Globalization.CultureInfo.InvariantCulture)
            : "";
        DropOnTimeout = settings.OnTimeout == "drop";
        RulesChanged?.Invoke();
    }

    private async Task Act(Func<Task> action)
    {
        try
        {
            await action();
            Notice = null;
        }
        catch (HiccupException e)
        {
            Notice = Describe(e);
        }
        await Refresh();
    }

    private static string Describe(Exception e) => e is HiccupException.Failed f ? f.message : e.Message;
}
