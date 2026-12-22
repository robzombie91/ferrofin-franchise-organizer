using System.Text.Json;
using System.Text.Json.Nodes;
using Jellyfin.Extensions.Json;
using Jellyfin.Plugin.FranchiseOrganizer.Library;
using Jellyfin.Plugin.FranchiseOrganizer.Model;
using Jellyfin.Plugin.FranchiseOrganizer.Services;
using Jellyfin.Plugin.FranchiseOrganizer.Storage;
using Jellyfin.Plugin.FranchiseOrganizer.Views;

namespace Jellyfin.Plugin.FranchiseOrganizer.Tests;

/// <summary>What the C# plugin answers to random administration of a franchise: the second half of GoldenExport.cs.</summary>
internal static class GoldenAdmin
{
    private static readonly Guid User = Guid.Parse("00000000-0000-0000-0000-000000000001");
    // As FranchiseStore writes files.
    private static readonly JsonSerializerOptions File = new() { PropertyNamingPolicy = JsonNamingPolicy.CamelCase, Converters = { new System.Text.Json.Serialization.JsonStringEnumConverter() } };
    private static readonly JsonSerializerOptions Request = new(File) { DefaultIgnoreCondition = System.Text.Json.Serialization.JsonIgnoreCondition.WhenWritingNull };

    private static JsonNode? Json(object? value) => JsonSerializer.SerializeToNode(value, JsonDefaults.PascalCaseOptions);

    private static JsonNode? Stored(FranchiseDocument doc) => JsonSerializer.SerializeToNode(doc, File);

    private static JsonNode? Try(Func<JsonNode?> ask)
    {
        try { return ask(); }
        catch (FranchiseException e) { return new JsonObject { ["Refused"] = e.Error.ToString(), ["Message"] = e.Message }; }
    }

    /// <summary>File names, with and without dates, for the episodes.</summary>
    public static JsonObject Files(Random r, World w, IReadOnlyList<MediaItem> series)
    {
        string[] months = ["Jan", "February", "Sept", "May", "june", "December", "Oct."];
        foreach (var s in series)
        {
            foreach (var e in w.Users.Indexes[s.Id])
            {
                w.Users.SeriesOfEpisode[e.Id] = (s.Id, s.Name);
                int d = r.Next(1, 33), m = r.Next(1, 14), y = r.Next(1998, 2003);
                var month = months[r.Next(months.Length)];
                w.Users.Files[e.Id] = "/media/" + r.Next(10) switch
                {
                    0 => $"Show {y}-{m:00}-{d:00} name.mkv",
                    1 => $"Show S01E{d:00} {month} {d}, {y}.mkv",
                    2 => $"Show - {d}{(r.Next(2) == 0 ? "th" : string.Empty)} {month} {y}.mkv",
                    3 => $"Show {m:00}.{d:00}.{y}.mkv",
                    4 => $"Show - 05 - {month} {y}.mkv",
                    5 => $"Show {y}.{m}.{d} vs {month}.{d}.{y}.mkv",
                    6 => $"DD5.1.{y} {d}x{m}.mkv",
                    7 => $"{y}_{m:00}_{d:00}_{d:00}-{m:00}-{y}.mkv",
                    _ => $"Show S{m:00}E{d:00}.mkv"
                };
            }

            w.Users.Types[s.Id] = "Series";
            w.Users.Dates[s.Id] = new DateTime(2000, 1, 1, 0, 0, 0, DateTimeKind.Utc).AddDays(r.Next(60));
        }

        return new JsonObject(w.Users.Files.Select(f => KeyValuePair.Create(f.Key.ToString("N"), (JsonNode?)f.Value)));
    }

    public static JsonObject Run(Random r, World w, FranchiseDocument doc)
    {
        bool Chance(int percent) => r.Next(100) < percent;
        T Pick<T>(IReadOnlyList<T> from) => from[r.Next(from.Count)];
        T? Maybe<T>(int percent, T value) where T : struct => Chance(percent) ? value : null;
        Guid NewId() { var b = new byte[16]; r.NextBytes(b); return new Guid(b); }
        bool CanSee(Guid id) => w.Users.Visible.Contains(id);
        var media = w.Library.Items.Select(i => i.Id).ToList();
        var draft = new DraftService(w.Views);
        var diagnostics = new DraftDiagnostics(w.Browser, w.Resolver, w.Users);
        var result = new JsonObject();

        var drafts = new JsonArray();
        var changed = doc;
        for (var n = 0; n < 2; n++)
        {
            var views = doc.Views.Select(v => v.Id).ToList();
            var nodes = doc.Views.SelectMany(v => v.All()).Select(x => x.Id).ToList();
            string[] ops = ["addNode", "addNode", "addNode", "removeNode", "moveNode", "moveNode", "updateNode", "setOverride", "setOverride", "setEntryOverride", "setEntryOverride", "setAnchor", "clearAnchor",
                "setEpisodeRange", "createView", "updateView", "deleteView", "setDefaultView", "nonsense"];
            var operations = new List<DraftOperation>();
            for (var i = 0; i < 14; i++)
            {
                var op = Pick(ops);
                var type = Pick(new[] { "series", "season", "item", "item", "group", "other" });
                var add = op == "addNode";
                var node = add ? NewId() : Chance(95) && nodes.Count > 0 ? Pick(nodes) : NewId();
                var view = Chance(96) ? Pick(views) : NewId();
                if (op == "createView") { view = NewId(); }
                var anchor = add && type == "item" && Chance(40);
                operations.Add(new DraftOperation
                {
                    Op = op, ViewId = view, NodeId = node, Type = add ? type : null, ItemId = add ? Maybe(97, Chance(97) ? Pick(media) : NewId()) : null,
                    SeasonNumber = add && type == "season" ? r.Next(-1, 5) : op == "setOverride" ? Maybe(50, r.Next(-1, 4)) : null,
                    FirstEpisode = op == "setEpisodeRange" || (add && Chance(25)) ? Maybe(70, r.Next(0, 6)) : null, LastEpisode = op == "setEpisodeRange" || (add && Chance(25)) ? Maybe(70, r.Next(3, 9)) : null,
                    Category = add || (op == "updateNode" && Chance(50)) ? Maybe(60, Pick(Enum.GetValues<EntryCategory>())) : null,
                    Name = (add && type == "group") || op is "createView" or "updateView" || (op == "updateNode" && Chance(50)) ? Pick(new[] { "One", " Two ", "Three", "", null }) : null,
                    GroupKind = (add && type == "group") || (op == "updateNode" && Chance(20)) ? Maybe(60, Pick(Enum.GetValues<GroupKind>())) : null,
                    ParentGroupId = (add || op == "moveNode") && Chance(25) && nodes.Count > 0 ? Pick(nodes) : null, Index = add || op == "moveNode" ? Maybe(70, r.Next(-1, 8)) : null,
                    AnchorSeriesItemId = anchor ? Pick(media) : null, AnchorSeason = anchor ? Maybe(90, r.Next(-1, 4)) : null, AnchorEpisode = anchor ? r.Next(0, 9) : null, AnchorPlacement = anchor ? Maybe(50, Pick(Enum.GetValues<AnchorPlacement>())) : null,
                    SeriesItemId = op == "setAnchor" ? Maybe(95, Pick(media)) : null, Season = op is "setAnchor" or "setEntryOverride" ? Maybe(85, r.Next(-1, 4)) : null, Episode = op is "setAnchor" or "setEntryOverride" ? Maybe(85, r.Next(0, 9)) : null,
                    DisplayName = op == "setOverride" ? Pick(new[] { "Shown", " ", null }) : null, DisplayNumber = op == "setOverride" ? Maybe(30, r.Next(9)) : null, Position = op == "setOverride" ? Maybe(40, r.Next(-4, 20) / 4.0) : null,
                    Hidden = op is "setOverride" or "setEntryOverride" or "updateView" ? Maybe(50, Chance(60)) : null, Date = op == "setEntryOverride" ? Maybe(60, new DateTime(2000, 1, 1, 0, 0, 0, DateTimeKind.Utc).AddDays(r.Next(90))) : null,
                    CopyFromViewId = op == "createView" ? Maybe(60, Pick(views)) : null, Presentation = op is "createView" or "updateView" ? Maybe(40, Pick(Enum.GetValues<Presentation>())) : null,
                    Ordering = op is "createView" or "updateView" ? Maybe(40, Pick(Enum.GetValues<ViewOrdering>())) : null
                });
                if (add) { nodes.Add(node); }
                if (op == "createView") { views.Add(view); }
            }

            var skip = n == 0 || Chance(50);
            var applied = draft.Apply(doc, operations, CanSee, skip);
            if (applied.Invalid is null) { changed = applied.Document; }
            drafts.Add(new JsonObject
            {
                ["operations"] = JsonSerializer.SerializeToNode(operations, Request), ["skip"] = skip, ["document"] = Stored(applied.Document), ["failures"] = Json(applied.Failures), ["invalid"] = applied.Invalid,
                ["problems"] = applied.Invalid is null ? Json(diagnostics.Analyze(User, applied.Document)) : null, ["keyProblems"] = applied.Invalid is null ? Json(diagnostics.Analyze(null, applied.Document)) : null
            });
        }

        result["drafts"] = drafts;
        result["changed"] = Stored(changed);

        var query = new DateQuery(Pick(new[] { null, "all", "suspicious", "missing", "inherited", "overridden", "suggested", "review", "changed", "moved", "uncorrectable" }), Pick(new[] { null, null, null, "show 1", "s1e2", "2X3", "MAY", "é" }),
            Chance(30) ? Pick(w.Library.Items).Id : null, Maybe(50, r.Next(0, 3)), r.Next(3), 40);
        var viewId = Chance(97) ? doc.Views[0].Id : NewId();
        result["dates"] = new JsonObject
        {
            ["view"] = viewId.ToString("N"), ["query"] = JsonSerializer.SerializeToNode(query, Request),
            ["same"] = Try(() => Json(new DateDiagnostics(w.Browser, w.Users).Report(User, doc, doc, viewId, new DateQuery(Limit: 200)))),
            ["report"] = Try(() => Json(new DateDiagnostics(w.Browser, w.Users).Report(User, doc, changed, viewId, query)))
        };

        var templates = new TemplateService(w.Library, w.Resolver);
        var exported = Try(() => { var e = TemplateService.Export(changed); return new JsonObject { ["template"] = JsonNode.Parse(TemplateReader.Write(e.Template)), ["warnings"] = Json(e.Warnings) }; });
        var template = new JsonObject { ["export"] = exported?.DeepClone() };
        if (exported?["template"] is { } t)
        {
            var parsed = TemplateReader.Parse(t.ToJsonString());
            var mode = Pick(Enum.GetValues<TemplateTarget>());
            var choices = parsed.Titles.Where(_ => Chance(45)).Select(x => new TemplateChoice(x.Key, Pick(new[] { TitleUse.Auto, TitleUse.Item, TitleUse.Item, TitleUse.Missing, TitleUse.Omit }), Maybe(90, w.Library.Items.FirstOrDefault(i => i.Name == x.Title && Chance(80))?.Id ?? Pick(media)))).ToList();
            var into = Chance(90) ? doc : null;
            var name = Pick(new[] { null, " New name " });
            template["mode"] = mode.ToString();
            template["choices"] = JsonSerializer.SerializeToNode(choices, Request);
            template["into"] = into is not null;
            template["name"] = name;
            template["preview"] = Try(() => Json(templates.Preview(parsed, CanSee, into is null ? null : (into, "\"tag\""), mode)));
            template["built"] = Try(() => Stored(templates.Build(parsed, choices, CanSee, mode, into, name)));

            // The same file with one value spoiled: where and why it is refused.
            var broken = new JsonArray();
            for (var i = 0; i < 12; i++)
            {
                var copy = t.DeepClone();
                Spoil(r, copy);
                var text = copy.ToJsonString();
                string? problem = null;
                try { TemplateReader.Parse(text); }
                catch (FranchiseException e) { problem = e.Message; }
                broken.Add(new JsonObject { ["text"] = text, ["problem"] = problem });
            }

            template["broken"] = broken;
        }

        result["template"] = template;
        result["settings"] = Settings(r, w, doc.Id);
        return result;
    }

    private static void Spoil(Random r, JsonNode root)
    {
        var places = new List<(JsonNode Parent, string? Key, int Index)>();
        void Walk(JsonNode? n)
        {
            if (n is JsonObject o) { foreach (var p in o) { places.Add((o, p.Key, 0)); Walk(p.Value); } }
            if (n is JsonArray a) { for (var i = 0; i < a.Count; i++) { places.Add((a, null, i)); Walk(a[i]); } }
        }

        Walk(root);
        var (parent, key, index) = places[r.Next(places.Count)];
        var old = key is not null ? parent[key] : parent[index];
        JsonNode? value = old?.GetValueKind() switch
        {
            JsonValueKind.Number => JsonValue.Create(r.Next(4) switch { 0 => -2000, 1 => 100000, 2 => 3, _ => 0 }),
            JsonValueKind.String => JsonValue.Create(r.Next(4) switch { 0 => string.Empty, 1 => new string('x', 201), 2 => "a\u0001b", _ => "other" }),
            JsonValueKind.Array => old.AsArray().Count > 0 && r.Next(2) == 0 ? new JsonArray(old.DeepClone().AsArray().Append(old[0]!).Select(x => x?.DeepClone()).ToArray()) : new JsonArray(),
            _ => old?.DeepClone()
        };
        if (key is not null && r.Next(6) == 0) { parent.AsObject()["date"] = "2001-02-30"; }
        else if (key is not null) { parent[key] = value; }
        else { parent[index] = value; }
    }

    private static JsonArray Settings(Random r, World w, Guid id)
    {
        bool Chance(int percent) => r.Next(100) < percent;
        T Pick<T>(IReadOnlyList<T> from) => from[r.Next(from.Count)];
        string[] modes = ["flat", "grouped", "manual", "chronological", " flat ", "other"];
        var libraries = Enumerable.Range(1, 3).Select(i => new DisplayLibrary(new Guid(i, 0, 0, new byte[8]), "L" + i, ["/lib/" + i])).ToList();
        var steps = new JsonArray();
        for (var i = 0; i < 12; i++)
        {
            List<DisplayLibrary>? shown = Chance(30) ? libraries.Where(_ => Chance(50)).Reverse().ToList() : null;
            List<string>? hidden = Chance(35) ? modes.Where(_ => Chance(30)).ToList() : null;
            if (Chance(25))
            {
                var d = new NewFranchiseDefaults(Chance(70), Chance(50), shown, hidden, Chance(40) ? Pick(modes) : null, Pick(new[] { "all", "seasons", "disabled", "x", " " }), Chance(50));
                steps.Add(new JsonObject { ["defaults"] = JsonSerializer.SerializeToNode(d, Request), ["error"] = Error(() => w.Settings.SetDefaults(d, null)) });
            }
            else if (Chance(25))
            {
                var fields = Enum.GetValues<DefaultFields>().Where(f => f is not (DefaultFields.None or DefaultFields.All) && Chance(60)).Aggregate(DefaultFields.None, (a, b) => a | b);
                var names = Api.AdminSettingsController.FieldNames.Where(p => fields.HasFlag(p.Value)).Select(p => p.Key).ToList();
                var differs = w.Settings.Differences(id, fields);
                steps.Add(new JsonObject { ["apply"] = Json(names), ["differs"] = Json(Api.AdminSettingsController.FieldNames.Where(p => differs.HasFlag(p.Value)).Select(p => p.Key)), ["error"] = Error(() => w.Settings.ApplyDefaults(id, fields)) });
            }
            else
            {
                var c = new PresentationChange(Chance(30) ? Chance(50) : null, Chance(30) ? Chance(50) : null, Chance(30) ? Pick(new[] { "Text", " ", new string('d', 4001) }) : null, Chance(30) ? Pick(new[] { "Sort", "", "a\tb", new string('s', 201) }) : null,
                    shown, Chance(20) ? new FranchiseArtwork(Chance(50) ? id : null, null) : null, hidden, Chance(30) ? Pick([.. modes, ""]) : null, Chance(30) ? Pick(new[] { "all", "seasons", " disabled ", "x" }) : null);
                steps.Add(new JsonObject { ["change"] = JsonSerializer.SerializeToNode(c, Request), ["error"] = Error(() => w.Settings.Apply(id, c, null)) });
            }

            var m = w.Settings.ModesOf(id);
            steps[^1]!["state"] = new JsonObject
            {
                ["shows"] = w.Settings.ShowsInLibrary(id), ["hides"] = w.Settings.HidesOriginals(id), ["description"] = w.Settings.DescriptionOf(id), ["sort"] = w.Settings.SortNameOf(id),
                ["libraries"] = Json(w.Settings.DisplayLibrariesOf(id).Select(l => l.Id)), ["hidden"] = Json(m.Hidden), ["default"] = m.Default, ["viewer"] = w.Settings.InlineViewerOf(id), ["poster"] = Json(w.Settings.ArtworkOf(id).PosterSourceId),
                ["defaults"] = JsonSerializer.SerializeToNode(w.Settings.Defaults(), Request)
            };
        }

        return steps;
    }

    private static string? Error(Action action)
    {
        try { action(); return null; }
        catch (FranchiseException e) { return e.Message; }
    }
}
