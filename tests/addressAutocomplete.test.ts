import test from "node:test";
import assert from "node:assert/strict";
import { computeInlineAutocomplete } from "../src/addressAutocomplete.ts";
import type { AddressSuggestion } from "../src/types.ts";

function makeSuggestion(overrides: Partial<AddressSuggestion>): AddressSuggestion {
  return {
    id: "history:1",
    kind: "history",
    title: "Example",
    url: "https://example.com/",
    displayUrl: "example.com",
    faviconDataUrl: null,
    tabId: null,
    searchQuery: null,
    ...overrides,
  };
}

test("completes host prefix from history while preserving typed casing", () => {
  const items: AddressSuggestion[] = [
    makeSuggestion({
      url: "https://github.com/ItzEvhyx/Nimble-browser",
      displayUrl: "github.com/ItzEvhyx/Nimble-browser",
      title: "Nimble Browser",
    }),
  ];
  const match = computeInlineAutocomplete("Git", items);
  assert.ok(match);
  assert.equal(match.completedText, "Github.com");
  assert.equal(match.suffix, "hub.com");
  assert.equal(match.resolvedUrl, "https://github.com/");
});

test("completes full path once user types a slash", () => {
  const items: AddressSuggestion[] = [
    makeSuggestion({
      url: "https://github.com/ItzEvhyx/Nimble-browser",
      displayUrl: "github.com/ItzEvhyx/Nimble-browser",
    }),
  ];
  const match = computeInlineAutocomplete("github.com/itz", items);
  assert.ok(match);
  assert.equal(match.completedText, "github.com/itzEvhyx/Nimble-browser");
  assert.equal(match.suffix, "Evhyx/Nimble-browser");
  assert.equal(match.resolvedUrl, "https://github.com/ItzEvhyx/Nimble-browser");
});

test("strips www. and completes registrable root domain for subdomain history", () => {
  const wwwItems = [
    makeSuggestion({
      url: "https://www.youtube.com/watch?v=123",
      displayUrl: "www.youtube.com/watch?v=123",
    }),
  ];
  const yt = computeInlineAutocomplete("you", wwwItems);
  assert.ok(yt);
  assert.equal(yt.completedText, "youtube.com");
  assert.equal(yt.suffix, "tube.com");

  const subItems = [
    makeSuggestion({
      url: "https://ph.pinterest.com/pin/123/",
      displayUrl: "ph.pinterest.com/pin/123/",
    }),
  ];
  const pin = computeInlineAutocomplete("pinteres", subItems);
  assert.ok(pin);
  assert.equal(pin.completedText, "pinterest.com");
  assert.equal(pin.suffix, "t.com");
});

test("completes previous search queries from history when no host matches", () => {
  const items: AddressSuggestion[] = [
    makeSuggestion({
      url: "https://www.google.com/search?q=pinterest+image+downloader",
      displayUrl: "www.google.com/search?q=pinterest+image+downloader",
      title: "pinterest image downloader - Google Search",
    }),
  ];
  const match = computeInlineAutocomplete("pinterest im", items);
  assert.ok(match);
  assert.equal(match.completedText, "pinterest image downloader");
  assert.equal(match.suffix, "age downloader");
  assert.equal(match.resolvedUrl, null);
});

test("returns null for empty input or non-prefix matches", () => {
  const items = [makeSuggestion({ url: "https://example.com/" })];
  assert.equal(computeInlineAutocomplete("", items), null);
  assert.equal(computeInlineAutocomplete("   ", items), null);
  assert.equal(computeInlineAutocomplete("zzz", items), null);
});
