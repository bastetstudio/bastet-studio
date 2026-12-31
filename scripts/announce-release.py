#!/usr/bin/env python3
"""Email license holders that a release is out (backend function `release-announce`).

The email lists the release's changes the way the changelog does: the bullets under
"## Changes" in the GitHub release notes, without the non-app commits (scripts/gen-releases.py
picks them). The release workflow runs it once a release is published; the backend sends each
version once, so running it again for the same version sends nothing.

  RELEASE_ANNOUNCE_TOKEN=… GH_TOKEN=… python3 scripts/announce-release.py v1.4.0
  … python3 scripts/announce-release.py v1.4.0 --test-to you@example.com   # only to you
  … python3 scripts/announce-release.py v1.4.0 --print                     # show the changes, send nothing
  RELEASE_ANNOUNCE_TOKEN=… python3 scripts/announce-release.py --install-template
      # create or replace the Resend Template the email is made from (template.ts) and publish it

The one-time "ScreenForge is now Bastet Studio" email (rebrand.ts), after the domain cutover:
  … python3 scripts/announce-release.py --install-rebrand               # put it in Resend
  … python3 scripts/announce-release.py --rebrand --test-to you@example.com
  … python3 scripts/announce-release.py --rebrand                       # count who would get it
  … python3 scripts/announce-release.py --rebrand --send                # send it, once ever
"""
import argparse
import importlib.util
import json
import os
import sys
import urllib.error
import urllib.request
from pathlib import Path

FUNCTION = os.environ.get("ANNOUNCE_URL", "https://kxpppjdcqkxpybdawxum.supabase.co/functions/v1/release-announce")

# gen-releases.py has a hyphen in its name: load it by path for its changelog rules
_spec = importlib.util.spec_from_file_location("gen_releases", Path(__file__).resolve().parent / "gen-releases.py")
gen = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(gen)


def fetch_release(tag):
    token = os.environ.get("GH_TOKEN") or os.environ.get("GITHUB_TOKEN")
    req = urllib.request.Request(f"https://api.github.com/repos/{gen.REPO}/releases/tags/{tag}", headers={"Accept": "application/vnd.github+json", "User-Agent": "screenforge-announce"})
    if token:
        req.add_header("Authorization", f"Bearer {token}")
    with urllib.request.urlopen(req, timeout=30) as r:
        return json.load(r)


def post(body):
    token = os.environ.get("RELEASE_ANNOUNCE_TOKEN")
    if not token:
        sys.exit("RELEASE_ANNOUNCE_TOKEN is not set")
    req = urllib.request.Request(FUNCTION, data=json.dumps(body).encode(), method="POST", headers={"Content-Type": "application/json", "x-announce-token": token})
    try:
        with urllib.request.urlopen(req, timeout=300) as r:
            return json.load(r)
    except urllib.error.HTTPError as e:
        sys.exit(f"release-announce answered {e.code}: {e.read().decode(errors='replace')}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("tag", nargs="?", help="release tag, e.g. v1.4.0")
    ap.add_argument("--install-template", action="store_true", help="create or replace the Resend Template and publish it")
    ap.add_argument("--install-rebrand", action="store_true", help="create or replace the one-time rename email in Resend")
    ap.add_argument("--rebrand", action="store_true", help="the one-time rename email: counts the recipients unless --send is given")
    ap.add_argument("--send", action="store_true", help="with --rebrand: really send it to every license holder")
    ap.add_argument("--test-to", help="send only to this address and record nothing")
    ap.add_argument("--print", action="store_true", help="print the changes and send nothing")
    a = ap.parse_args()
    if a.install_template:
        print(json.dumps(post({"action": "install_template"})))
        return
    if a.install_rebrand:
        print(json.dumps(post({"action": "install_rebrand"})))
        return
    if a.send and (not a.rebrand or a.test_to):
        ap.error("--send goes with --rebrand, without --test-to")
    if a.rebrand:
        if a.tag:
            ap.error("--rebrand takes no release tag")
        body = {"action": "rebrand", "confirm": a.send}
        if a.test_to:
            body["test_to"] = a.test_to
        reply = post(body)
        print(json.dumps(reply))
        if reply.get("failed"):
            sys.exit(f"{reply['failed']} emails were not sent (see the function's logs)")
        return
    if not a.tag:
        ap.error("a release tag is needed")

    release = fetch_release(a.tag)
    if release.get("draft") or release.get("prerelease"):
        print(f"{a.tag} is a draft or pre-release: no email")
        return
    version = gen.version(release)
    # the email's slots are plain text (template.ts)
    changes = [gen.plain(c) for c in gen.changes(release.get("body"))]
    print(f"Bastet Studio {version}: {len(changes)} changes")
    for c in changes:
        print(f"  - {c}")
    if a.print:
        return

    body = {"version": version, "changes": changes}
    if a.test_to:
        body["test_to"] = a.test_to
    reply = post(body)
    print(json.dumps(reply))
    if reply.get("failed"):
        sys.exit(f"{reply['failed']} emails were not sent (see the function's logs)")


if __name__ == "__main__":
    main()
