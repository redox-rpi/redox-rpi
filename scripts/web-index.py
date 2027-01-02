#!/usr/bin/env python3
"""Write the start page of the build host's web server: <root>/index.html.

    scripts/web-index.py page [<published dir>]
    scripts/web-index.py repo <package dir> [--title T] [--purpose TEXT]
                         [--purpose-de TEXT] [--boards rpi3,zero2w,pi400]
                         [--recipes <dir> --packages <name>...]

The page lists every package repository (a folder with a repo.toml) and, for
each family under sdcard/, the newest card (#1807). It is one static file
without outside fonts or scripts, in German or English by the browser's
language, and takes the server's address from the browser. Each card has the
command that writes it with SwiftFlash; the source's name there is the name of
the host that writes the page.

  page   writes the page. scripts/publish-sdcard.sh runs it after each card.
  repo   first writes repo.meta.json next to the repository's repo.toml, then
         the page. scripts/publish-pkg-repo.sh runs it after each publish.
         repo.meta.json holds title, purpose, boards, the date, and the
         descriptions of the named packages from their recipes (<package>.toml
         has none). What is not given stays as it was. A repository without a
         purpose is shown as a test repository.

The web root is $REDOX_WEB_ROOT (default /srv/tftp). For a folder outside it
both commands do nothing, so a publish to another place makes no page.
Written atomically, one run at a time. Needs Python 3.11 or newer.
"""

import argparse
import contextlib
import datetime
import fcntl
import html
import importlib.util
import json
import os
import re
import socket
import tempfile
import tomllib
from pathlib import Path
from urllib.parse import quote

ROOT = Path(__file__).resolve().parent.parent
TARGET = "aarch64-unknown-redox"
META = "repo.meta.json"
BOARDS = {"rpi3": "Pi 3B+", "zero2w": "Zero 2 W", "pi400": "Pi 400"}
# For "pkg install": small programs, not a part of the system that comes first by name.
EXAMPLES = ("kibi", "nano", "curl", "bash", "tcc", "rsync", "rpi-games", "rpi-desktop")
HOST = '<span class="host">http://&lt;server&gt;</span>'    # the browser fills it in
GITHUB = "https://github.com/redox-rpi"

_spec = importlib.util.spec_from_file_location("sdcard_index", ROOT / "scripts/sdcard-index.py")
sdcard_index = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(sdcard_index)


def read_toml(path):
    try:
        with open(path, "rb") as f:
            return tomllib.load(f)
    except (OSError, ValueError):
        return {}


def read_json(path):
    try:
        data = json.loads(Path(path).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}
    return data if isinstance(data, dict) else {}


def write(path, text):
    """Replace path in one step: a reader sees the old or the new file."""
    fd, tmp = tempfile.mkstemp(dir=path.parent, prefix="." + path.name + ".")
    try:
        with open(fd, "w", encoding="utf-8") as f:
            f.write(text)
        os.chmod(tmp, 0o644)
        os.replace(tmp, path)
    except BaseException:
        os.unlink(tmp)
        raise


@contextlib.contextmanager
def lock(root):
    """One writer at a time, or an older scan could replace a newer page."""
    fd = os.open(root, os.O_RDONLY)
    try:
        fcntl.flock(fd, fcntl.LOCK_EX)
        yield
    finally:
        os.close(fd)


def descriptions(recipes, names):
    """package -> description, from the recipes of the build."""
    found = {}
    for folder, dirs, files in os.walk(recipes):
        if "recipe.toml" not in files:
            continue
        dirs.clear()    # the sources below a recipe are not recipes
        name = os.path.basename(folder)
        if name in names:
            recipe = read_toml(os.path.join(folder, "recipe.toml"))
            package = recipe.get("package")
            text = (package if isinstance(package, dict) else {}).get("description") or recipe.get("description")
            if isinstance(text, str) and text.strip():
                found[name] = " ".join(text.split())
    return found


def write_meta(directory, args):
    path = directory / META
    meta = read_json(path)
    for key in ("title", "purpose", "purpose_de", "boards"):
        value = getattr(args, key)
        if value:
            meta[key] = value
    meta["date"] = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    if args.recipes:
        meta["descriptions"] = {**meta.get("descriptions", {}),
                                **descriptions(args.recipes, set(args.packages))}
    write(path, json.dumps(meta, indent=2, ensure_ascii=False, sort_keys=True) + "\n")


def repositories(root):
    """Every folder with a repo.toml, the newest first."""
    repos = []
    for folder, dirs, files in os.walk(root):
        dirs[:] = [d for d in dirs if not d.startswith(".")]
        if "repo.toml" not in files:
            continue
        folder = Path(folder)
        index, meta = read_toml(folder / "repo.toml"), read_json(folder / META)
        listed = index.get("packages")
        texts = meta.get("descriptions")
        texts = texts if isinstance(texts, dict) else {}
        packages = []
        for name in sorted(listed if isinstance(listed, dict) else {}):
            info = read_toml(folder / (name + ".toml"))
            packages.append({"name": name, "version": str(info.get("version", "")),
                             "date": str(info.get("time_identifier", ""))[:10],
                             "text": str(texts.get(name, ""))})
        # pkg adds the target directory to an address, unless the line says "flat".
        flat = folder.name != TARGET
        base = folder if flat else folder.parent
        rel = base.relative_to(root).as_posix()
        boards = meta.get("boards")
        repos.append({
            "path": "" if rel == "." else "/" + quote(rel), "flat": flat,
            "title": str(meta.get("title") or ("/" if rel == "." else rel)),
            "purpose": str(meta.get("purpose", "")),
            "purpose_de": str(meta.get("purpose_de") or meta.get("purpose", "")),
            "boards": [b for b in (boards if isinstance(boards, list) else []) if b in BOARDS],
            "build_id": str(index.get("build_id", "")),
            "date": str(meta.get("date") or sdcard_index.iso((folder / "repo.toml").stat().st_mtime)),
            "packages": packages})
    return sorted(repos, key=lambda r: r["date"], reverse=True)


def source_name():
    """What `swiftflash source add` calls this server. No host name in this repository."""
    return re.sub(r"[^a-z0-9-]", "", socket.gethostname().split(".")[0].lower()) or "redox"


def card_boards(name, meta, manifest):
    """The board a card was made for; empty when nothing says so."""
    if meta.get("board") in BOARDS:
        return [meta["board"]]
    board = sdcard_index.board(name, manifest)
    if board == "pi400":
        return ["pi400"]
    if board == "zero2w" or "zero" in name:
        return ["zero2w"]
    return ["rpi3"] if board else []


def standard_families():
    """image name -> boards, from the table "Our images" of docs/standard-images.md."""
    try:
        text = (ROOT / "docs/standard-images.md").read_text(encoding="utf-8")
    except OSError:
        return {}
    table = text.partition("\n## Our images")[2].partition("\n## ")[0]
    rows = [line.split("|") for line in table.splitlines() if line.startswith("| **")]
    found = {}
    for row in rows:
        name = re.search(r"`([^`]+)`", row[4]) if len(row) > 5 else None
        if name:
            found[name[1]] = [b for b, label in BOARDS.items() if label.removeprefix("Pi 3") in row[2]]
    return found


def swiftflash_picks(directory):
    """family -> the file SwiftFlash takes: the newest in index.json, which may
    name a file that is gone (the rule of scripts/sdcard-check.py)."""
    newest = {}
    images = read_json(directory / "index.json").get("images")
    for entry in images if isinstance(images, list) else []:
        key = (str(entry.get("date", "")), str(entry.get("version", "")))
        family = entry.get("family")
        if family and (family not in newest or key > newest[family][0]):
            newest[family] = (key, entry.get("file"))
    return {family: file for family, (_, file) in newest.items()}


def cards(directory):
    """The newest card of every family, the newest first."""
    newest = {}
    standard, picks = standard_families(), swiftflash_picks(directory)
    for path in directory.glob("*.img.xz") if directory.is_dir() else ():
        if path.is_symlink() or not path.is_file() or path.name.startswith("."):
            continue
        meta = read_json(str(path) + ".meta.json")
        manifest = sdcard_index.manifest_for(str(path))
        match = sdcard_index.NAME.match(path.name) or sdcard_index.HASH.match(path.name)
        family = str(meta.get("family") or (match and match["family"]) or path.name)
        stat = path.stat()
        card = {"family": family, "file": path.name, "size": stat.st_size,
                "build_id": str(meta.get("build_id") or manifest.get("build_id")
                                or meta.get("version") or (match and match["version"]) or ""),
                "date": str(meta.get("date") or manifest.get("built") or sdcard_index.iso(stat.st_mtime)),
                "boards": standard.get(family) or card_boards(path.name, meta, manifest),
                "standard": family in standard,
                "picked": bool(meta) and picks.get(family) == path.name}
        if family not in newest or card["date"] > newest[family]["date"]:
            newest[family] = card
    return sorted(newest.values(), key=lambda c: c["date"], reverse=True)


STYLE = """
:root{color-scheme:light dark;--bg:#f6f6f4;--box:#fff;--text:#1d1f21;--soft:#5c6166;--line:#d9dadb;--mark:#a3290f}
@media(prefers-color-scheme:dark){:root{--bg:#17181a;--box:#212326;--text:#e8e8e6;--soft:#a5aab0;--line:#3a3d41;--mark:#ff9a7d}}
html[lang=de] [lang=en],html[lang=en] [lang=de]{display:none}
*{box-sizing:border-box}[hidden]{display:none!important}
body{margin:0 auto;max-width:62rem;padding:1.2rem 1rem 3rem;background:var(--bg);color:var(--text);font:16px/1.5 system-ui,sans-serif}
h1{font-size:1.6rem;margin:.2rem 0}h2{font-size:1.25rem;margin:2.2rem 0 .6rem}h3{font-size:1.05rem;margin:0;overflow-wrap:anywhere}
a{color:var(--mark)}p{margin:.4rem 0}.soft{color:var(--soft);font-size:.9rem;overflow-wrap:anywhere}
.box{background:var(--box);border:1px solid var(--line);border-radius:8px;padding:.9rem 1rem;margin:.7rem 0}
.board{display:inline-block;border:1px solid var(--line);border-radius:4px;padding:0 .4rem;margin-right:.3rem;font-size:.85rem}
.copy{display:flex;gap:.5rem;align-items:start;margin:.4rem 0}
.copy code{flex:1;min-width:0;background:var(--bg);border:1px solid var(--line);border-radius:4px;padding:.45rem .6rem;overflow-wrap:anywhere;font-size:.9rem}
button,input{font:inherit;color:inherit;background:var(--box);border:1px solid var(--line);border-radius:4px;padding:.4rem .7rem;min-height:2.6rem}
button{cursor:pointer}input{width:100%}summary{cursor:pointer;padding:.5rem 0}
table{width:100%;border-collapse:collapse;font-size:.9rem}td,th{text-align:left;vertical-align:top;padding:.35rem .6rem .35rem 0;border-top:1px solid var(--line);overflow-wrap:anywhere}
td:nth-child(3){white-space:nowrap}
@media(max-width:38rem){thead{display:none}tr{display:block;border-top:1px solid var(--line);padding:.4rem 0}td{display:inline;border:0;padding:0 .5rem 0 0}td:first-child{font-weight:600}td:last-child{display:block}}
"""

SCRIPT = """
document.documentElement.lang=(navigator.language||"en").toLowerCase().startsWith("de")?"de":"en";
addEventListener("DOMContentLoaded",function(){
  var de=document.documentElement.lang=="de";
  document.title=de?"Redox auf dem Raspberry Pi: Pakete und Karten":"Redox on the Raspberry Pi: packages and cards";
  document.querySelectorAll(".host").forEach(function(e){e.textContent=location.origin});
  document.querySelectorAll(".copy button").forEach(function(b){b.hidden=false;b.onclick=function(){
    // navigator.clipboard needs https; this works over plain http too.
    var s=getSelection(),r=document.createRange();r.selectNodeContents(b.previousElementSibling);
    s.removeAllRanges();s.addRange(r);
    if(document.execCommand("copy")){b.textContent=de?"Kopiert":"Copied"}}});
  var q=document.getElementById("q"),n=document.getElementById("hits");
  q.placeholder=de?"z. B. curl oder Kalender":"e.g. curl or calendar";
  document.getElementById("search").hidden=false;
  q.oninput=function(){
    var words=q.value.toLowerCase().split(/\\s+/).filter(Boolean),all=0;
    document.querySelectorAll(".repo").forEach(function(box){
      var hits=0;
      box.querySelectorAll("tbody tr").forEach(function(row){
        var t=row.textContent.toLowerCase(),ok=words.every(function(w){return t.includes(w)});
        row.hidden=!ok;if(ok)hits++});
      all+=hits;box.hidden=words.length>0&&!hits;box.querySelector("details").open=words.length>0});
    n.textContent=!words.length?"":de?all+" Treffer":all+(all==1?" match":" matches")};
});
"""


def both(de, en):
    return '<span lang="de">%s</span><span lang="en">%s</span>' % (de, en)


def board_tags(ids):
    return "".join('<span class="board">%s</span>' % BOARDS[b] for b in ids) or \
        '<span class="board">%s</span>' % both("Board unbekannt", "board unknown")


def copy_line(code):
    return '<div class="copy"><code>%s</code><button type="button" hidden>%s</button></div>' % (
        code, both("Kopieren", "Copy"))


def repo_box(repo):
    e = html.escape
    url = HOST + e(repo["path"])
    line = ("flat " if repo["flat"] else "") + url
    names = [p["name"] for p in repo["packages"]]
    example = next((n for n in EXAMPLES if n in names), names[0] if names else None)
    out = ['<section class="box repo"><h3>%s</h3>' % e(repo["title"])]
    if repo["purpose"]:
        out.append("<p>%s</p>" % both(e(repo["purpose_de"]), e(repo["purpose"])))
    if repo["boards"] or repo["purpose"]:
        out.append("<p>%s</p>" % board_tags(repo["boards"]))
    count = len(names)
    out.append('<p class="soft">%s · %s · %s</p>' % (
        both("%d %s" % (count, "Paket" if count == 1 else "Pakete"),
             "%d %s" % (count, "package" if count == 1 else "packages")),
        e(repo["date"][:10]), e(repo["build_id"])))
    out.append(copy_line("echo '%s' &gt; /etc/pkg.d/40_redox-rpi" % line))
    if example:
        out.append(copy_line("pkg install " + e(example)))
    rows = "".join("<tr><td>%s</td><td>%s</td><td>%s</td><td>%s</td></tr>" % tuple(
        e(p[k]) for k in ("name", "version", "date", "text")) for p in repo["packages"])
    out.append("<details><summary>%s</summary><table><thead><tr><th>%s</th><th>Version</th><th>%s</th><th>%s</th>"
               "</tr></thead><tbody>%s</tbody></table></details></section>" % (
                   both("Alle Pakete", "All packages"), both("Paket", "Package"), both("Datum", "Date"),
                   both("Beschreibung", "Description"), rows))
    return "".join(out)


def card_box(card):
    e = html.escape
    file = quote(card["file"], safe="+")    # curl -O names the file as the address has it
    if card["picked"]:
        command = "sudo swiftflash %s:%s" % (source_name(), e(card["family"]))
    else:
        command = "curl -O %s/sdcard/%s &amp;&amp; sudo swiftflash %s" % (HOST, file, file)
    return ('<section class="box"><h3>%s</h3><p class="soft">%s · %s</p><p>%s %s</p>%s'
            '<p><a href="/sdcard/%s">%s</a> (%d MB)</p></section>') % (
        e(card["family"]), e(card["date"][:10]), e(card["build_id"]),
        both("Nur für:", "Only for:") if card["boards"] else "", board_tags(card["boards"]),
        copy_line(command), file, both("Herunterladen", "Download"), round(card["size"] / 1e6))


def page(root):
    repos, images = repositories(root), cards(root / "sdcard")
    none = '<p class="soft">%s</p>' % both("Zurzeit keine.", "None at the moment.")

    def section(de, en, boxes, note=""):
        return "<h2>%s</h2>%s%s" % (both(de, en), note, "".join(boxes) or none)

    links = [("/pkg/", "Ordner der Paketquellen", "Folder of the repositories"),
             ("/sdcard/", "Ordner der Karten", "Folder of the cards"),
             (GITHUB + "/pkg/releases", "Pakete der Releases", "Packages of the releases"),
             (GITHUB + "/redox-rpi/releases", "Karten der Releases", "Cards of the releases"),
             (GITHUB + "/redox-rpi/blob/main/docs/standard-images.md", "Welche Karte wofür (Englisch)",
              "Which card is for what")]
    text = "\n".join([
        '<!DOCTYPE html>\n<html lang="en"><head><meta charset="utf-8">',
        '<meta name="viewport" content="width=device-width, initial-scale=1">',
        "<title>Redox on the Raspberry Pi: packages and cards</title>",
        "<style>%s</style><script>%s</script></head><body>" % (STYLE, SCRIPT),
        "<h1>%s</h1>" % both("Redox auf dem Raspberry Pi", "Redox on the Raspberry Pi"),
        "<p>%s</p>" % both("Paketquellen und SD-Karten auf diesem Server.",
                           "Package repositories and SD cards on this server."),
        "<p>%s</p>" % " · ".join('<a href="%s">%s</a>' % (url, both(de, en)) for url, de, en in links),
        '<p id="search" hidden><label for="q">%s</label><input id="q" type="search" autocomplete="off">'
        '<span id="hits" class="soft" role="status"></span></p>' % both("Paket suchen", "Search for a package"),
        section("Paketquellen", "Package repositories", [repo_box(r) for r in repos if r["purpose"]],
                '<p class="soft">%s</p>' % both(
                    "Die erste Zeile stellt eine Karte auf die Quelle um (als root). Von diesem Server "
                    "benutzt pkg immer nur eine Quelle.",
                    "The first line switches a card to the repository (as root). pkg uses only one "
                    "repository of this server at a time.")),
        section("Karten", "Cards", [card_box(c) for c in images if c["standard"]],
                '<p class="soft">%s</p>%s' % (both(
                    "Jeweils die neueste. Einmal auf dem eigenen Rechner die Quelle für SwiftFlash einrichten:",
                    "The newest of each. Set up the source for SwiftFlash once on your computer:"),
                    copy_line("swiftflash source add %s %s/sdcard/" % (source_name(), HOST)))),
        section("Test-Paketquellen", "Test repositories", [repo_box(r) for r in repos if not r["purpose"]],
                '<p class="soft">%s</p>' % both("Für einzelne Tests gebaut, nicht für den Alltag.",
                                                "Built for single tests, not for daily use.")),
        section("Test-Karten", "Test cards", [card_box(c) for c in images if not c["standard"]],
                '<p class="soft">%s</p>' % both("Für einzelne Tests gebaut, nicht für den Alltag.",
                                                "Built for single tests, not for daily use.")),
        "</body></html>\n"])
    write(root / "index.html", text)
    print("start page: %d package repositories, %d card families" % (len(repos), len(images)))


def board_list(text):
    ids = [b for b in text.split(",") if b]
    bad = [b for b in ids if b not in BOARDS]
    if bad or not ids:
        raise argparse.ArgumentTypeError("boards are: " + ", ".join(BOARDS))
    return ids


def main():
    parser = argparse.ArgumentParser(description="Write the start page of the build host's web server.")
    sub = parser.add_subparsers(dest="command", required=True)
    p = sub.add_parser("page")
    p.add_argument("directory", nargs="?")
    p = sub.add_parser("repo")
    p.add_argument("directory")
    p.add_argument("--title")
    p.add_argument("--purpose")
    p.add_argument("--purpose-de")
    p.add_argument("--boards", type=board_list)
    p.add_argument("--recipes")
    p.add_argument("--packages", nargs="*", default=[])
    args = parser.parse_args()

    root = Path(os.environ.get("REDOX_WEB_ROOT") or "/srv/tftp").resolve()
    directory = Path(args.directory).resolve() if args.directory else root
    if not root.is_dir() or not directory.is_relative_to(root):
        return
    with lock(root):
        if args.command == "repo":
            write_meta(directory, args)
        page(root)


if __name__ == "__main__":
    main()
