import { expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import { adminTranslator } from "./messages";
import { RunFields } from "./run-dialog";
import { KINDS, RUN_PARAMS } from "./types";

// Astryx's NumberInput is a text field with role="spinbutton": its bounds render as aria-valuemin and
// aria-valuemax (no native min or max), and a typed value outside them is clamped when the field commits it.
test("each count field carries the bounds the API accepts", () => {
  const t = adminTranslator("en");
  for (const kind of KINDS) {
    const html = renderToStaticMarkup(
      <RunFields
        kind={kind}
        t={t}
        params={{}}
        onChange={() => {}}
        onEntryError={() => {}}
      />,
    );
    const counts = (RUN_PARAMS[kind] ?? []).flatMap((p) =>
      p.type === "count" ? [p] : [],
    );
    const fields = [...html.matchAll(/role="spinbutton"[^>]*/g)].map(
      (m) => m[0],
    );
    expect(fields.length, kind).toBe(counts.length);
    counts.forEach((p, i) => {
      expect(fields[i], `${kind} ${p.name}`).toContain(
        `aria-valuemin="${p.min}"`,
      );
      expect(fields[i], `${kind} ${p.name}`).toContain(
        `aria-valuemax="${p.max}"`,
      );
    });
  }
});

test("the console offers the owner's bounds", () => {
  const bounds = Object.fromEntries(
    Object.entries(RUN_PARAMS).map(([kind, params]) => [
      kind,
      params.flatMap((p) =>
        p.type === "count" ? [[p.name, p.min, p.max]] : [],
      ),
    ]),
  );
  expect(bounds).toEqual({
    incremental: [["max_pages", 1, 10000]],
    refresh: [["batch", 1, 5000]],
    sweep: [["max_pages", 1, 10000]],
    enrich: [["batch", 1, 5000]],
    embed: [["batch", 1, 256]],
    localize: [],
  });
});
