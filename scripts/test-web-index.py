#!/usr/bin/env python3
"""Host test for scripts/web-index.py: a small sample web root, no network.

    scripts/test-web-index.py
"""
import json
import os
import re
import socket
import subprocess
import sys
import tempfile
from html.parser import HTMLParser
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent
TARGET = "aarch64-unknown-redox"
fails = 0


def check(cond, msg):
    global fails
    print(("PASS " if cond else "FAIL ") + msg)
    if not cond:
        fails += 1


class Tags(HTMLParser):
    """Every opened tag is closed again, in order."""
    def __init__(self):
        super().__init__()
        self.open, self.ok = [], True

    def handle_starttag(self, tag, attrs):
        if tag not in ("meta", "input"):
            self.open.append(tag)

    def handle_endtag(self, tag):
        self.ok = self.ok and bool(self.open) and self.open.pop() == tag


def make_repo(folder, build_id, packages):
    folder.mkdir(parents=True)
    (folder / "repo.toml").write_text('build_id = "%s"\n\n[packages]\n' % build_id +
                                      "".join('"%s" = "00"\n' % n for n in packages))
    for name, version in packages.items():
        (folder / (name + ".toml")).write_text(
            'name = "%s"\nversion = "%s"\ntime_identifier = "2026-12-26T13:05:52Z"\n' % (name, version))


def make_card(folder, family, version, date, **more):
    name = "%s-%s.img.xz" % (family, version)
    (folder / name).write_bytes(b"x" * 2_000_000)
    (folder / (name + ".meta.json")).write_text(json.dumps(
        {"family": family, "version": version, "build_id": version, "date": date, **more}))
    return name


with tempfile.TemporaryDirectory() as tmp:
    tmp = Path(tmp)
    root = tmp / "www"
    pkg, sdcard = root / "pkg", root / "sdcard"
    sdcard.mkdir(parents=True)

    def run(*args):
        p = subprocess.run([sys.executable, str(SCRIPTS / "web-index.py"), *map(str, args)], text=True,
                           capture_output=True, env={**os.environ, "REDOX_WEB_ROOT": str(root)})
        if p.returncode:
            print(p.stderr)
        return p.returncode

    def page():
        return (root / "index.html").read_text()

    def box(text, title):
        return next((b for b in text.split("<section ") if "<h3>%s</h3>" % title in b), "")

    check(run("page") == 0 and "None at the moment" in page(), "an empty web root gives a page")

    make_repo(pkg / TARGET, "v1-general", {"base": "0.1", "kibi": "0.3.2"})
    make_repo(pkg / "pi400", "v1-pi400", {"<b>odd": "1&2"})
    make_repo(pkg / "t1", "v1-test", {"ddc": "0.1.0"})
    (pkg / "no-repo").mkdir()
    recipes = tmp / "recipes"
    for name, text in (("kibi", "Small editor"), ("ddc", "Not asked for")):
        (recipes / "x" / name).mkdir(parents=True)
        (recipes / "x" / name / "recipe.toml").write_text('[package]\ndescription = "%s"\n' % text)
    (recipes / "broken").mkdir()
    (recipes / "broken/recipe.toml").write_text("[")

    check(run("repo", pkg / TARGET, "--title", "General", "--purpose", "For <all>", "--purpose-de", "Für alle",
              "--boards", "rpi3,zero2w", "--recipes", recipes, "--packages", "kibi", "base", "broken") == 0, "repo: describes one")
    text = page()
    general, test = box(text, "General"), box(text, "pkg/t1")
    check("v1-general" in general and "2 packages" in general and "0.3.2" in general and "2026-12-26" in general,
          "a repository has its build ID, number of packages, versions and dates")
    check("Small editor" in general and "Not asked for" not in text, "descriptions come from the named recipes")
    check("Für alle" in general and "For &lt;all&gt;" in general, "the purpose is there in both languages")
    check("Pi 3B+" in general and "Zero 2 W" in general and "Pi 400" not in general, "a repository names its boards")
    check("echo '<span class=\"host\">http://&lt;server&gt;</span>/pkg' &gt; /etc/pkg.d/" in general,
          "the line of a repository with the target folder has no flat")
    check("echo 'flat <span" in test and "</span>/pkg/t1' &gt;" in test, "the line of a flat repository has it")
    check("pkg install kibi" in general and "pkg install ddc" in test, "the install example is a listed package")
    check(text.index("General</h3>") < text.index("Test repositories") < text.index("pkg/t1</h3>"),
          "a repository without a purpose is a test repository")
    check("no-repo" not in text, "a folder without repo.toml is not listed")
    check("<b>odd" not in text and "&lt;b&gt;odd" in text and "1&amp;2" in text, "names and versions are escaped")

    check(run("repo", pkg / TARGET, "--recipes", recipes, "--packages", "base") == 0 and
          "Für alle" in box(page(), "General") and "Small editor" in page(),
          "repo: a later publish keeps the purpose and the descriptions")
    (pkg / TARGET / "repo.meta.json").write_text("{")
    check(run("page") == 0 and "pkg</h3>" in page(), "a damaged description does not stop the page")
    check(run("repo", pkg / "t1", "--boards", "pi5") != 0, "an unknown board is refused")

    old = make_card(sdcard, "redox-rpi", "v0.9.0", "2026-12-10T00:00:00Z")
    new = make_card(sdcard, "redox-rpi", "v0.10.0", "2026-12-19T00:00:00Z")
    make_card(sdcard, "redox-rpi-zero1", "v0.11.0-dev-1-gabc+x1", "2026-12-20T00:00:00Z")
    make_card(sdcard, "redox-rpi-pi400-min-direct", "v0.11.0-dev-2-gabc+x1", "2026-12-21T00:00:00Z")
    (sdcard / (new + ".manifest.toml")).write_text('config = "config/raspi3bp-release-netboot.toml"\n')
    (sdcard / "redox-rpi-latest.img.xz").symlink_to(new)
    plain = "redox-rpi-odd-v0.1.0.img.xz"    # copied in by hand: no .meta.json, nothing says the board
    (sdcard / plain).write_bytes(b"x")
    entries = [{"file": p.name, "family": p.name.split("-v0.")[0], "version": "v0",
                "date": json.loads(Path(str(p) + ".meta.json").read_text())["date"]}
               for p in sdcard.glob("*.img.xz") if Path(str(p) + ".meta.json").exists() and not p.is_symlink()]
    (sdcard / "index.json").write_text(json.dumps({"images": entries}))
    check(run("page", sdcard) == 0, "page: after a card")
    text = page()
    release, zero, pi400 = (box(text, f) for f in ("redox-rpi", "redox-rpi-zero1", "redox-rpi-pi400-min-direct"))
    check('href="/sdcard/%s"' % new in release and old not in text, "the newest card of a family, by date")
    check("latest" not in text, "the -latest links are left out")
    check("Pi 3B+" in release and "Zero 2 W" in release and "2026-12-19" in release and "(2 MB)" in release,
          "the release card names both boards, its date and size")
    check("Zero 2 W" in zero and "Pi 3B+" not in zero and "Pi 400" in pi400, "other cards name their board")
    check('-gabc+x1.img.xz"' in zero, "a + stays in the link, so curl -O keeps the file name")
    check(text.index(">redox-rpi<") < text.index("Test cards") < text.index(">redox-rpi-zero1<"),
          "the images of docs/standard-images.md come before the test cards")

    source = re.sub(r"[^a-z0-9-]", "", socket.gethostname().split(".")[0].lower())
    host = '<span class="host">http://&lt;server&gt;</span>'
    check(text.count("swiftflash source add %s %s/sdcard/<" % (source, host)) == 1, "the source is set up once")
    check("<code>sudo swiftflash %s:redox-rpi</code><button" % source in release, "a card has its swiftflash command")
    check(all("Only for:" in b for b in (release, zero, pi400)), "the board stands at the command")
    odd = box(text, "redox-rpi-odd")
    check("<code>curl -O %s/sdcard/%s &amp;&amp; sudo swiftflash %s</code>" % (host, plain, plain) in odd and
          ":redox-rpi-odd" not in odd, "a file without .meta.json gets the curl form")
    check("board unknown" in odd and "Only for:" not in odd, "an unknown board is not guessed")
    entries.append({"file": "gone.img.xz", "family": "redox-rpi-zero1", "version": "v9", "date": "2027-01-01"})
    (sdcard / "index.json").write_text(json.dumps({"images": entries}))
    run("page")
    check("curl -O" in box(page(), "redox-rpi-zero1"), "the curl form when swiftflash would take another file")
    (sdcard / "index.json").write_text("[")
    check(run("page") == 0 and "curl -O" in box(page(), "redox-rpi"), "a damaged index.json does not stop the page")

    tags = Tags()
    tags.feed(text)
    check(tags.ok and not tags.open, "every tag is closed")
    check(not re.search(r'(src=|@import|url\(|<link)', text), "no outside fonts, scripts or styles")
    check((root / "index.html").stat().st_mode & 0o777 == 0o644, "the web server can read the page")
    check(sorted(p.name for p in root.iterdir()) == ["index.html", "pkg", "sdcard"], "nothing else is left behind")

    before, outside = page(), tmp / "release"
    make_repo(outside, "v2", {"a": "1"})
    check(run("repo", outside, "--purpose", "x") == 0 and run("page", outside) == 0 and page() == before and
          not (outside / "repo.meta.json").exists(), "a folder outside the web root changes nothing")

print("ok" if fails == 0 else "%d failed" % fails)
sys.exit(1 if fails else 0)
