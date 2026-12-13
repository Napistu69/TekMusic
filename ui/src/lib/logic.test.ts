import { describe, expect, it } from "vitest";
import { DEFAULT_SETTINGS, THEMES, normalizeSettings, resolveTheme, contrastRatio, themeKey } from "./theme";
import { EQ_BANDS_HZ, curveDb, effectivePreamp, formatGain, formatLong, formatTime, lineAt, moveItem, nudgeOffset, pagesFor, qualityLabel, tagDiff, tagFormValues, tagProblems, wordAt } from "./logic";
import { COMMANDS, LINKS, artUrl, isDesktop, safeFileName } from "./api";
import type { Lyrics, TagData } from "./types";

describe("themes", () => {
  it("default is named simply Ember, and Jungle uses the exact TekTribe colours", () => {
    expect(DEFAULT_SETTINGS.theme).toBe("ember");
    expect(THEMES.ember.label).toBe("Ember");
    expect(THEMES.jungle.label).toBe("Jungle");
    const j = THEMES.jungle.vars;
    expect([j.text, j.accent, j.bg3, j.button]).toEqual(["#ffffff", "#005500", "#00aa00", "#00ff7f"]);
  });
  it("old names and junk fall back safely", () => {
    expect(themeKey("TekTribe Ember")).toBe("ember");
    expect(themeKey("JUNGLE")).toBe("jungle");
    expect(themeKey(42)).toBe("ember");
  });
  it("custom colours apply on top and stay readable", () => {
    const s = normalizeSettings({ theme: "custom", custom: { text: null, accent: "#112233", background: "#f0f0f0", button: "#123456" } });
    const v = resolveTheme(s);
    expect(v.light).toBe(true);
    expect(v.button).toBe("#123456");
    expect(contrastRatio(v.buttonText, v.button)).toBeGreaterThan(4.5);
    expect(contrastRatio(v.accentText!, v.bg2)).toBeGreaterThanOrEqual(4.5);
  });
  it("normalising clamps, cleans colours, keeps update check off and the network list empty", () => {
    const s = normalizeSettings({ fontSize: 99, fontFamily: "Comic Sans", volume: 7, custom: { text: "red", accent: "#ABCDEF", background: null, button: null }, networkHosts: ["evil.example"], updateCheck: "yes" as unknown as boolean, eq: { enabled: true, preampDb: 40, bandsDb: [30, -30], autoPreamp: true, preset: "x" } });
    expect(s.fontSize).toBe(24);
    expect(s.fontFamily).toBe("Segoe UI");
    expect(s.volume).toBe(1);
    expect(s.custom.text).toBeNull();
    expect(s.custom.accent).toBe("#abcdef");
    expect(s.networkHosts).toEqual([]);
    expect(s.updateCheck).toBe(false);
    expect(s.eq.bandsDb).toEqual([12, -12, 0, 0, 0, 0, 0, 0, 0, 0]);
    expect(s.eq.preampDb).toBe(12);
    expect(normalizeSettings(null).updateCheck).toBe(false);
  });
});

describe("formatting", () => {
  it("times", () => {
    expect(formatTime(0)).toBe("0:00");
    expect(formatTime(187_400)).toBe("3:07");
    expect(formatTime(3_723_000)).toBe("1:02:03");
    expect(formatTime(null)).toBe("0:00");
    expect(formatLong(90 * 60000)).toBe("1 h 30 min");
    expect(formatLong(0)).toBe("0 min");
    expect(formatGain(-3.2)).toBe("-3.20 dB");
    expect(formatGain(1)).toBe("+1.00 dB");
  });
  it("quality labels", () => {
    expect(qualityLabel({ codec: "FLAC", sampleRate: 44100, bitDepth: 16, bitrateKbps: 900, lossless: true })).toBe("FLAC · 16-bit · 44.1 kHz");
    expect(qualityLabel({ codec: "MP3", sampleRate: 48000, bitDepth: null, bitrateKbps: 320, lossless: false })).toBe("MP3 · 320 kbps · 48 kHz");
  });
});

describe("synced lyrics", () => {
  const ly: Lyrics = { synced: true, fileOffsetMs: 0, title: null, artist: null, album: null, source: "sidecar", lines: [
    { timeMs: 1000, text: "one", words: [] }, { timeMs: 3000, text: "two three", words: [{ timeMs: 3000, text: "two " }, { timeMs: 3500, text: "three" }] }, { timeMs: 6000, text: "four", words: [] },
  ] };
  it("highlights the right line, with the user offset", () => {
    expect(lineAt(ly, 500, 0)).toBeNull();
    expect(lineAt(ly, 1000, 0)).toBe(0);
    expect(lineAt(ly, 5999, 0)).toBe(1);
    expect(lineAt(ly, 6000, 0)).toBe(2);
    expect(lineAt(ly, 2500, 500)).toBe(1);
    expect(lineAt(ly, 3200, -500)).toBe(0);
    expect(lineAt({ ...ly, synced: false }, 5000, 0)).toBeNull();
  });
  it("word timing and offset nudges", () => {
    expect(wordAt(ly, 1, 3200, 0)).toBe(0);
    expect(wordAt(ly, 1, 3600, 0)).toBe(1);
    expect(nudgeOffset(0, 1)).toBe(250);
    expect(nudgeOffset(-599_900, -1)).toBe(-600_000);
  });
});

describe("equalizer maths (same as eq.rs)", () => {
  it("each band peaks at its centre within 0.5 dB", () => {
    EQ_BANDS_HZ.forEach((hz, i) => {
      const bands = Array(10).fill(0); bands[i] = 6;
      expect(Math.abs(curveDb(bands, hz) - 6)).toBeLessThan(0.5);
    });
  });
  it("flat is flat, and auto-preamp removes the largest boost", () => {
    expect(curveDb(Array(10).fill(0), 1000)).toBe(0);
    const eq = { enabled: true, preampDb: 0, bandsDb: [6, 0, 0, 0, 0, 0, 0, 0, 0, 0], autoPreamp: true, preset: "x" };
    expect(effectivePreamp(eq)).toBeLessThan(-5.5);
    expect(effectivePreamp({ ...eq, autoPreamp: false })).toBe(0);
  });
});

describe("tag editor", () => {
  const t = { title: "A", artist: "B", album: null, albumArtist: null, genre: "Rock", year: 1997, trackNo: 3, discNo: null, comment: null, lyrics: null } as unknown as TagData;
  it("sends only changed fields; empty clears", () => {
    const before = tagFormValues(t);
    expect(before.year).toBe("1997");
    expect(tagDiff(before, { ...before, title: "A2", genre: "" })).toEqual({ title: "A2", genre: "" });
    expect(tagDiff(before, { ...before, title: " A " })).toEqual({});
  });
  it("catches bad numbers before saving", () => {
    const v = tagFormValues(t);
    expect(tagProblems(v)).toEqual([]);
    expect(tagProblems({ ...v, year: "next year", trackNo: "3/12", discNo: "x" })).toHaveLength(2);
  });
});

describe("lists", () => {
  it("move and paging", () => {
    expect(moveItem([1, 2, 3, 4], 0, 2)).toEqual([2, 3, 1, 4]);
    expect(moveItem([1, 2, 3], 2, 0)).toEqual([3, 1, 2]);
    expect(moveItem([1, 2], 5, 0)).toEqual([1, 2]);
    expect(pagesFor(150, 450, 200)).toEqual([0, 1, 2]);
    expect(pagesFor(5, 4, 200)).toEqual([]);
  });
});

describe("bridge", () => {
  it("commands are unique, links are only GitHub and overseer.ae", () => {
    expect(new Set(COMMANDS).size).toBe(COMMANDS.length);
    expect(Object.values(LINKS)).toEqual(["https://github.com/Napistu69/TekMusic", "https://overseer.ae"]);
  });
  it("art and file names", () => {
    expect(isDesktop).toBe(false);
    expect(artUrl("abcd", 128)).toBeNull();
    expect(safeFileName('My: "Best"/Mix?')).toBe("My_ _Best__Mix_");
    expect(safeFileName("...")).toBe("playlist");
  });
});
