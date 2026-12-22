using System.Text.Json;
using System.Text.Json.Nodes;
using Jellyfin.Extensions.Json;
using Jellyfin.Plugin.FranchiseOrganizer.Library;
using Jellyfin.Plugin.FranchiseOrganizer.Model;
using Jellyfin.Plugin.FranchiseOrganizer.Services;
using Jellyfin.Plugin.FranchiseOrganizer.Views;
using MediaBrowser.Model.Dto;
using Xunit;

namespace Jellyfin.Plugin.FranchiseOrganizer.Tests;

/// <summary>
/// Writes what the C# plugin answers for random franchises, for the Rust port to reproduce (crates/core/tests/golden.rs).
/// Copy this file and GoldenAdmin.cs into the test project of a scratch copy of jellyfin-franchise-organizer and run it with GOLDEN_OUT set:
/// GOLDEN_OUT=.../crates/core/tests/golden.json dotnet test --filter GoldenExport (GOLDEN_CASES: how many, 25 by default)
/// </summary>
public sealed class GoldenExport
{
    private static readonly Guid User = Guid.Parse("00000000-0000-0000-0000-000000000001");
    private static readonly DateTime Start = new(2000, 1, 1, 0, 0, 0, DateTimeKind.Utc);

    [Fact]
    public async Task Export()
    {
        if (Environment.GetEnvironmentVariable("GOLDEN_OUT") is not { Length: > 0 } path) { return; }
        var cases = new JsonArray();
        var count = int.TryParse(Environment.GetEnvironmentVariable("GOLDEN_CASES"), out var n) ? n : 25;
        for (var seed = 1; seed <= count; seed++) { cases.Add(await Case(new Random(seed))); }
        File.WriteAllText(path, cases.ToJsonString() + "\n");
    }

    private static Guid NewId(Random r) { var b = new byte[16]; r.NextBytes(b); return new Guid(b); }

    private static JsonNode? Json(object? value) => JsonSerializer.SerializeToNode(value, JsonDefaults.PascalCaseOptions);

    private static async Task<JsonNode> Case(Random r)
    {
        using var w = new World();
        var users = w.Users;
        bool Chance(int percent) => r.Next(100) < percent;
        T Pick<T>(IReadOnlyList<T> from) => from[r.Next(from.Count)];
        DateTime? Day() => Chance(70) ? Start.AddDays(r.Next(120)) : null;

        MediaItem Media(string name, MediaKind kind)
        {
            var item = new MediaItem(NewId(r), kind, name, "/media/" + name, new Dictionary<string, string> { ["Tvdb"] = name }, null);
            w.Library.Items.Add(item);
            users.Names[item.Id] = name;
            if (Chance(88)) { users.Visible.Add(item.Id); }
            return item;
        }

        var series = new List<MediaItem>();
        var seasonsJson = new JsonObject();
        for (var s = 0; s < r.Next(1, 4); s++)
        {
            var item = Media($"Show {s}", MediaKind.Series);
            series.Add(item);
            var seasons = new List<BaseItemDto>();
            var index = new List<EpisodeKey>();
            foreach (var number in Enumerable.Range(0, r.Next(1, 5)).Select(n => Chance(12) ? (int?)null : n).Append(Chance(10) ? 2019 : null))
            {
                var season = new BaseItemDto { Id = NewId(r), Name = number is null ? "Season Unknown" : $"Season {number}", IndexNumber = number };
                seasons.Add(season);
                var next = 1;
                for (var e = 0; e < r.Next(0, 9); e++)
                {
                    int? end = Chance(12) ? next + r.Next(1, 3) : null;
                    int? own = Chance(4) ? null : next;
                    var key = new EpisodeKey(NewId(r), season.Id, number, own, Day(), own is null ? null : end);
                    index.Add(key);
                    next = Chance(5) ? next : (end ?? next) + 1 + (Chance(8) ? 1 : 0); // repeated numbers and gaps
                    users.Names[key.Id] = $"{item.Name} {number}x{own}";
                    if (users.Visible.Contains(item.Id)) { users.Visible.Add(key.Id); }
                    if (Chance(40)) { users.Played.Add(key.Id); }
                    if (key.Date is { } d) { users.Dates[key.Id] = d; }
                }
            }

            // Jellyfin's order: by season number, episode number, then name.
            index = index.OrderBy(e => e.Season).ThenBy(e => e.Episode).ToList();
            seasons = seasons.OrderBy(x => x.IndexNumber).ToList();
            foreach (var season in seasons)
            {
                var own = index.Where(e => season.IndexNumber is { } n ? e.Season == n : e.SeasonId == season.Id).ToList();
                season.UserData = new UserItemDataDto { Key = "k", UnplayedItemCount = own.Count(e => !users.Played.Contains(e.Id)), Played = false };
                users.EpisodesOf[season.Id] = own.Select(e => users.Describe(User, [e.Id]).FirstOrDefault() ?? new BaseItemDto { Id = e.Id }).ToList();
            }

            users.SeasonsOf[item.Id] = seasons;
            users.Indexes[item.Id] = index;
            seasonsJson[item.Id.ToString("N")] = new JsonObject
            {
                ["Seasons"] = Json(seasons.Select(x => new { x.Id, x.Name, x.IndexNumber, Unplayed = x.UserData!.UnplayedItemCount })),
                ["Episodes"] = Json(index)
            };
        }

        var films = Enumerable.Range(0, r.Next(1, 7)).Select(n => { var m = Media($"Film {n}", MediaKind.Movie); if (Day() is { } d) { users.Dates[m.Id] = d; } return m; }).ToList();
        // Specials placed on their own: an episode that also belongs to a series.
        var specials = new List<MediaItem>();
        foreach (var e in users.Indexes.Values.SelectMany(x => x).Where(_ => Chance(8)))
        {
            var special = new MediaItem(e.Id, MediaKind.Episode, users.Names[e.Id], "/media/" + e.Id, new Dictionary<string, string> { ["Tvdb"] = e.Id.ToString() }, null);
            w.Library.Items.Add(special);
            specials.Add(special);
        }

        var sources = series.Concat(films).Concat(specials).ToDictionary(i => i.Id, i => new FranchiseSource { Id = NewId(r), Ref = i.ToRef() });
        Guid Source(MediaItem i) => sources[i.Id].Id;
        int Season(MediaItem i) => TimelineEngine.SeasonKeys(users.SeasonsOf[i.Id].Select(x => new SeasonInfo(x.Id, x.IndexNumber)).ToList()).Values.ElementAt(r.Next(users.SeasonsOf[i.Id].Count));
        ItemNode Item(bool anchors)
        {
            var host = Pick(series);
            return new ItemNode
            {
                Id = NewId(r), SourceId = Source(Pick(films.Concat(specials).ToList())), Category = Pick(Enum.GetValues<EntryCategory>()),
                Anchor = anchors && Chance(70) ? new EpisodeAnchor(Source(host), Season(host), r.Next(0, 12), Pick(Enum.GetValues<AnchorPlacement>())) : null
            };
        }

        ViewNode Node()
        {
            var show = Pick(series);
            int? first = Chance(35) ? r.Next(1, 6) : null, last = Chance(35) ? r.Next(6, 10) : null;
            return r.Next(10) switch
            {
                < 3 => new SeriesNode { Id = NewId(r), SourceId = Source(show) },
                < 6 => new SeasonNode { Id = NewId(r), SourceId = Source(show), SeasonNumber = Season(show), FirstEpisode = first, LastEpisode = last },
                < 9 => Item(true),
                _ => new GroupNode { Id = NewId(r), Name = "Group", Kind = Pick(Enum.GetValues<GroupKind>()), Children = Enumerable.Range(0, r.Next(0, 4)).Select(_ => Item(false)).ToList() }
            };
        }

        var nodes = Enumerable.Range(0, r.Next(1, 9)).Select(_ => Node()).ToList();
        var view = new FranchiseView { Id = NewId(r), Name = "Order", Presentation = Pick(Enum.GetValues<Presentation>()), Nodes = nodes, SectionOverrides = [], Ordering = Pick(Enum.GetValues<ViewOrdering>()) };
        MediaItem? ShowOf(ViewNode n) => series.FirstOrDefault(s => Source(s) == ViewNodes.SourceOf(n));
        view = view with
        {
            SectionOverrides = view.All().Where(_ => Chance(25)).Select(n => new SectionOverride
            {
                Key = new SectionKey(n.Id, n is SeriesNode && Chance(70) ? Season(ShowOf(n)!) : null), DisplayName = Chance(50) ? "Own name" : null, DisplayNumber = Chance(30) ? r.Next(50) : null,
                Position = Chance(50) ? r.Next(-10, 60) / 10.0 + (Chance(20) ? 0.1 + 0.2 : 0) : null, Hidden = Chance(25)
            }).ToList(),
            EntryOverrides = view.All().Where(n => n is not GroupNode && Chance(40)).Select(n => new EntryOverride
            {
                Key = n is ItemNode ? new EntryKey(n.Id, null, null) : new EntryKey(n.Id, n is SeasonNode sn ? sn.SeasonNumber : Season(ShowOf(n)!), r.Next(1, 9)), Date = Day(), Hidden = Chance(30)
            }).ToList()
        };
        var doc = new FranchiseDocument { SchemaVersion = 4, Id = NewId(r), Name = "Golden", Sources = sources.Values.ToList(), Views = [view] };
        var stored = await w.Store.CreateAsync(doc);
        doc = stored.Document;

        async Task<JsonNode?> Answer<T>(Func<Task<T>> ask)
        {
            try { return Json(await ask()); }
            catch (FranchiseException e) { return new JsonObject { ["Refused"] = e.Error.ToString() }; }
        }

        var files = GoldenAdmin.Files(r, w, series);
        var admin = GoldenAdmin.Run(r, w, doc);
        var asked = new JsonObject
        {
            ["manual"] = await Answer(() => w.Browser.TimelineAsync(User, doc.Id, view.Id, TimelineOrder.Manual, 0, 500)),
            ["chronological"] = await Answer(() => w.Browser.TimelineAsync(User, doc.Id, view.Id, TimelineOrder.Chronological, 0, 500)),
            ["default"] = await Answer(() => w.Browser.TimelineAsync(User, doc.Id, view.Id, null, 3, 7)),
            ["outline"] = await Answer(() => w.Browser.OutlineAsync(User, doc.Id, view.Id, TimelineOrder.Manual)),
            ["next"] = await Answer(() => w.Browser.NextAsync(User, doc.Id, view.Id, TimelineOrder.Manual)),
            ["nextChronological"] = await Answer(() => w.Browser.NextAsync(User, doc.Id, view.Id, TimelineOrder.Chronological)),
            ["flat"] = await Answer(() => w.Browser.SectionsAsync(User, doc.Id, view.Id, true, 0, 200)),
            ["grouped"] = await Answer(() => w.Browser.SectionsAsync(User, doc.Id, view.Id, false, 0, 200)),
            ["views"] = await Answer(() => w.Browser.ViewsAsync(User, doc.Id))
        };
        var items = new JsonArray();
        foreach (var n in view.All())
        {
            foreach (var season in n is SeriesNode ? users.SeasonsOf[ShowOf(n)!.Id].Select(x => x.IndexNumber).Append(-1).Append(null).Distinct() : [null])
            {
                items.Add(new JsonObject { ["Node"] = n.Id.ToString("N"), ["Season"] = season, ["Answer"] = await Answer(() => w.Browser.ItemsAsync(User, doc.Id, view.Id, n.Id, season, 0, 200)) });
            }
        }

        asked["items"] = items;
        return new JsonObject
        {
            ["document"] = JsonNode.Parse(File.ReadAllText(w.MainFile(doc.Id))),
            ["media"] = Json(w.Library.Items.Select(i => new { i.Id, i.Kind, i.Name, i.Path, Tvdb = i.ProviderIds["Tvdb"] })),
            ["series"] = seasonsJson,
            ["names"] = new JsonObject(users.Names.Select(n => KeyValuePair.Create(n.Key.ToString("N"), (JsonNode?)n.Value))),
            ["dates"] = new JsonObject(users.Dates.Select(d => KeyValuePair.Create(d.Key.ToString("N"), Json(d.Value)))),
            ["visible"] = Json(users.Visible),
            ["played"] = Json(users.Played),
            ["answers"] = asked,
            ["files"] = files,
            ["seriesDates"] = new JsonObject(series.Select(i => KeyValuePair.Create(i.Id.ToString("N"), Json(users.Dates[i.Id])))),
            ["admin"] = admin
        };
    }
}
