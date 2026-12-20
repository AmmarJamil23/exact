"""XCTest steps for unmodified signed Notes apps. Keep the store at each upgrade."""

from collections import Counter
from typing import NamedTuple
import json


class Visit(NamedTuple):
    name: str
    build: str
    steps: list
    film: bool = False
    login: str = ""
    abrupt: bool = False


ALL = dict.fromkeys([
    "Monday", "Mondays", "New note", "Camp", "New notes", "New notes!",
    "One · 3", "One · 7", "Two · 3", "Two · 7"], 0)


def check(name, *titles, editor=None):
    rows = ALL | Counter(titles) if titles or not editor else {}
    if not editor:
        rows |= {"Add note": 1, "Save": 0, "Done": 0}
    return "book " + json.dumps({
        "name": name,
        "rows": rows,
        "fields": {"Title": editor} if editor else {},
    }, separators=(",", ":"), ensure_ascii=False)


def sign_in(account):
    return ["tap Sign in", "sheet", "wait Signed in as " + account]


def titles(account):
    a = "acct-a" if account else ""
    other = "acct-b"
    yield Visit("before", "writer", [
        "activate", *(sign_in(a) if account else []),
        "wait Add note", check("empty"), "type New note=Monday", "tap Add note",
        check("before", "Monday"), "open Monday", check("old-editor", editor="Monday"),
        "append Title=s", check("old-edit", editor="Mondays"), "tap save", "finish",
        check("old-saved", "Mondays"), "quit",
    ], login=a, abrupt=True)
    # The new build first sees the old store with the provider stopped.
    yield Visit("upgrade-offline", "defaults", ["activate", check("first-read", "Mondays"), "quit"])
    yield Visit("twins", "defaults", [
        "activate", check("upgrade", "Mondays"), "type New note=Camp", "tap Add note",
        check("first", "Mondays", "New note"), "tap Add note",
        check("twins", "Mondays", "New note", "New note"), "quit",
    ], film=True, login=a)
    saved = ("Mondays", "New note", "New notes")
    visible = () if account else saved
    yield Visit("edit", "defaults", [
        "activate", check("reopened", "Mondays", "New note", "New note"), "open New note",
        check("opened", editor="New note"), "append Title=s",
        check("edit", editor="New notes"), "tap save",
        check("after-save", *visible, editor="New notes"), "finish",
        check("saved", *saved), "open New notes",
        "append Title=!", check("unsaved", editor="New notes!"), "quit",
    ], film=True, login=a, abrupt=True)
    exit_account = ["tap Sign out", "wait Sign in"] if account else []
    yield Visit("offline", "defaults", ["activate", check("offline", *saved), *exit_account, "quit"], film=True)
    if account:
        yield Visit("other", "defaults", [
            "activate", *sign_in(other), check("other-empty"),
            "type New note=Camp", "tap Add note", check("other", "New note"), *exit_account, "quit",
        ], login=other)
        yield Visit("return", "defaults", [
            "activate", *sign_in(a), check("return", *saved), "quit",
        ], login=a)
    yield Visit("original", "writer", ["activate", check("original", *saved), "quit"])


def priorities():
    one, two = "One · 3", "Two · 7"
    yield Visit("seed", "new-field", [
        "activate", "type New note=One", "tap Add note", check("three", one), "quit",
    ])
    yield Visit("change", "changed-default", [
        "activate", check("still-three", one), "type New note=Two", "tap Add note",
        check("seven", one, two), "quit",
    ], film=True)
    for name in ["new-field", "required-field", "changed-default"]:
        yield Visit("read-" + name, name, ["activate", check("read-" + name, one, two), "quit"])
