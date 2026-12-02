import { expect, test } from "bun:test";
import { PULL } from "@/lib/motion";
import { rubber, springStops } from "./pull-prev";

test("rubber stretches one to one at first, then resists below its limit", () => {
  expect(rubber(-10)).toBe(0);
  expect(rubber(0)).toBe(0);
  expect(rubber(10)).toBeGreaterThan(9);
  expect(rubber(400)).toBeGreaterThan(rubber(200));
  expect(rubber(10_000)).toBeLessThanOrEqual(PULL.max);
  // the arm distance takes a deliberate pull: more than one small wheel step, less than a screen
  expect(rubber(60)).toBeLessThan(PULL.arm);
  expect(rubber(200)).toBeGreaterThan(PULL.arm);
});

test("springStops start at rest, overshoot once, and end exactly at the target", () => {
  const stops = springStops();
  expect(stops[0]).toBe(0);
  expect(stops.at(-1)).toBe(1);
  const peak = Math.max(...stops);
  expect(peak).toBeGreaterThan(1.05);
  expect(peak).toBeLessThan(1.2);
});
