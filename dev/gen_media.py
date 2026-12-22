#!/usr/bin/env python3
"""Generates the synthetic library used by the integration tests and timings.

Usage: gen_media.py OUT_DIR SAMPLE.mp4

Layout (all names are invented; NFO files carry titles, dates and provider ids, so no metadata provider is needed):
  shows/    147 series, visible to both users   (library "Shows")
  shows2/     3 series, hidden from the restricted user (library "More Shows")
  movies/   200 movies, hidden from the restricted user (library "Movies")

In total 150 series, 12,800 episode FILES and 200 movies. The franchise parts:
  Saga Main  shows   6 seasons x 50 + 5 specials (S00); S01E11E12 is one multi-episode file
  Saga Next  shows2  2 seasons x 50
  Ring A/B   shows   1,800 and 1,400 weekly episodes, seasons numbered by year ("large series")
  Ring C     shows2  800 weekly episodes
"""
import datetime as dt
import os
import shutil
import sys
from xml.sax.saxutils import escape

EPISODES = 12_800
SERIES = 150
MOVIES = 200


def write(path, text):
    with open(path, "w", encoding="utf-8") as f:
        f.write(text)


def series(root, name, tvdb, episodes, sample):
    """episodes: list of (season, first, last, date)."""
    base = os.path.join(root, f"{name} (2001)")
    os.makedirs(base, exist_ok=True)
    write(os.path.join(base, "tvshow.nfo"),
          f"<tvshow><title>{escape(name)}</title><year>2001</year><premiered>{episodes[0][3]}</premiered>"
          f"<plot>Synthetic series.</plot><uniqueid type=\"tvdb\" default=\"true\">{tvdb}</uniqueid><lockdata>true</lockdata></tvshow>")
    for season, first, last, date in episodes:
        folder = os.path.join(base, "Specials" if season == 0 else f"Season {season:02d}")
        os.makedirs(folder, exist_ok=True)
        tag = f"S{season:02d}E{first:02d}" + (f"-E{last:02d}" if last != first else "")
        stem = os.path.join(folder, f"{name} {tag}")
        shutil.copyfile(sample, stem + ".mp4")
        aired = f"<aired>{date}</aired>" if date else ""
        write(stem + ".nfo", "".join(
            f"<episodedetails><title>{escape(name)} {season}x{n:02d}</title><season>{season}</season><episode>{n}</episode>{aired}"
            f"<uniqueid type=\"tvdb\" default=\"true\">{tvdb * 100000 + season * 1000 % 90000 + n}</uniqueid><lockdata>true</lockdata></episodedetails>\n"
            for n in range(first, last + 1)))
    return len(episodes)


def weekly(start, count, step=7):
    """Weekly episodes, numbered within the year they aired in."""
    day, out, year, n = start, [], None, 0
    for _ in range(count):
        n = 1 if day.year != year else n + 1
        year = day.year
        out.append((year, n, n, day.isoformat()))
        day += dt.timedelta(days=step)
    return out


def seasons(count, per, start, step=7):
    day, out = start, []
    for s in range(1, count + 1):
        for e in range(1, per + 1):
            out.append((s, e, e, day.isoformat()))
            day += dt.timedelta(days=step)
    return out


def main():
    out, sample = sys.argv[1], sys.argv[2]
    shows, shows2, movies = (os.path.join(out, d) for d in ("shows", "shows2", "movies"))
    for d in (shows, shows2, movies):
        os.makedirs(d, exist_ok=True)

    main_eps = seasons(6, 51, dt.date(2001, 1, 7))
    # 51 numbers per season; in season 1 numbers 11 and 12 share one file, the other seasons drop number 51.
    main_eps = [e for e in main_eps if e[0] == 1 or e[1] <= 50]
    main_eps = [(1, 11, 12, e[3]) if e[:2] == (1, 11) else e for e in main_eps if e[:2] != (1, 12)]
    specials = [(0, n, n, d) for n, d in enumerate(["2001-03-10", "2002-02-02", None, "2004-05-05", "2006-06-06"], 1)]
    total = series(shows, "Saga Main", 9001, main_eps + specials, sample)
    total += series(shows2, "Saga Next", 9002, seasons(2, 50, dt.date(2006, 9, 3)), sample)
    total += series(shows, "Ring A", 9101, weekly(dt.date(1990, 1, 1), 1800), sample)
    total += series(shows, "Ring B", 9102, weekly(dt.date(1995, 1, 5), 1400), sample)
    total += series(shows2, "Ring C", 9103, weekly(dt.date(2005, 1, 4), 800), sample)

    rest = SERIES - 5
    left = EPISODES - total
    for i in range(rest):
        count = left // (rest - i)
        left -= count
        eps = [(1 + n // 20, 1 + n % 20, 1 + n % 20, (dt.date(1995 + i % 25, 1, 1) + dt.timedelta(days=7 * n)).isoformat()) for n in range(count)]
        total += series(shows if i else shows2, f"Filler Show {i + 1:03d}", 10000 + i, eps, sample)

    for i in range(1, MOVIES + 1):
        name = f"Saga Film {i}" if i <= 4 else f"Filler Film {i:03d}"
        date = {1: "2001-05-20", 2: "2003-07-04", 3: "2006-08-15", 4: "2008-12-25"}.get(i, f"{1960 + i % 60}-06-01")
        folder = os.path.join(movies, f"{name} ({date[:4]})")
        os.makedirs(folder, exist_ok=True)
        stem = os.path.join(folder, f"{name} ({date[:4]})")
        shutil.copyfile(sample, stem + ".mp4")
        write(stem + ".nfo", f"<movie><title>{escape(name)}</title><year>{date[:4]}</year><premiered>{date}</premiered>"
              f"<plot>Synthetic film.</plot><uniqueid type=\"tmdb\" default=\"true\">{700000 + i}</uniqueid><lockdata>true</lockdata></movie>")
    print(f"{SERIES} series, {total} episode files, {MOVIES} movies in {out}")


if __name__ == "__main__":
    main()
