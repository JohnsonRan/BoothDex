// Shapes of the admin API (crates/api/src/admin.rs, worker jobs.rs) and the fixed choices the console offers.

import type { GuestbookStatus } from "@/lib/api-types";
import type { AccountSession } from "@/lib/device";

export const KINDS = [
  "incremental",
  "details",
  "refresh",
  "sweep",
  "enrich",
  "embed",
  "localize",
] as const;
export type Kind = (typeof KINDS)[number];

export const STATUSES = [
  "queued",
  "running",
  "cancelling",
  "cancelled",
  "succeeded",
  "failed",
] as const;
export type JobStatus = (typeof STATUSES)[number];

export type Job = {
  id: number;
  kind: Kind;
  status: JobStatus;
  params: Record<string, unknown>;
  done: number;
  total: number | null;
  message: string | null;
  error: string | null;
  created_by: string;
  created_at: string;
  started_at: string | null;
  finished_at: string | null;
  log?: string;
};

export type Schedule = {
  kind: Kind;
  enabled: boolean;
  interval_minutes: number;
  params: Record<string, unknown>;
  next_run_at: string;
};

export type Overview = {
  now: string;
  data: {
    items: number;
    listed: number;
    delisted: number;
    needs_enrichment: number;
    /** of those, listed items the worker stopped trying (`GivenUpItems.attempts` failures) */
    enrich_given_up: number;
    published_24h: number;
    refreshed_24h: number;
    stalest_scrape: string | null;
    missing_images: number;
    users: number;
    favourites: number;
    saved_searches: number;
    db_bytes: number;
  };
  catalog: {
    version: number;
    db_version: number;
    docs: number;
    bitmap_bytes: number;
    loaded_at: string;
    build_secs: number;
  };
  worker: {
    alive: boolean;
    heartbeat_at: string | null;
    started_at: string | null;
    current_job: number | null;
    booth_requests: number;
    booth_errors: number;
    booth_rate_limited: number;
    rss_bytes: number | null;
  };
  live_jobs: Job[];
  system: {
    cpu_percent: number;
    cpu_count: number;
    mem_total: number;
    mem_used: number;
    load_avg: number | null;
    api_rss: number | null;
    api_cpu_percent: number | null;
    disk_total: number | null;
    disk_free: number | null;
    disk_mount: string | null;
  } | null;
  imgproxy: {
    reachable: boolean;
    requests?: number;
    hit_rate?: number;
    errors?: number;
    bytes_out?: number;
    disk_cache_mb?: number;
    memory_cache_mb?: number;
  } | null;
};

/** GET /api/admin/trends: the last 30 UTC days, oldest first (crates/api/src/admin/trends.rs). */
export type Trends = {
  /** Failed runs with no later successful run of the same kind; historical runs stay unchanged. */
  unresolved_failures: number;
  /** `fetched`: item pages fetched by the details and refresh runs that finished that day */
  days: { day: string; published: number; fetched: number }[];
  runs: { day: string; kind: Kind; status: JobStatus; n: number }[];
};

export type Ai = {
  base_url?: string | null;
  model?: string | null;
  api_key_set: boolean;
  api_key_hint?: string | null;
  reasoning_effort?: string;
  embed_model?: string | null;
  from_env?: Partial<
    Record<
      "base_url" | "model" | "api_key" | "reasoning_effort" | "embed_model",
      boolean
    >
  >;
};

/** An account row (admin/users.rs). */
export type AdminUser = {
  id: number;
  username: string;
  display_name: string;
  email: string;
  is_admin: boolean;
  disabled_at: string | null;
  created_at: string;
  last_sign_in_at: string | null;
};

export type AdminUserDetail = AdminUser & {
  favourites: number;
  saved_searches: number;
  views: number;
  sessions: AccountSession[];
};

/** The 8 schedule presets, in minutes. */
export const INTERVALS = [15, 30, 60, 180, 360, 720, 1440, 10080];

export const EFFORTS = [
  "none",
  "minimal",
  "low",
  "medium",
  "high",
  "xhigh",
] as const;

/** The safe run options per kind (owner ruling): flags, and counts with the worker's default and the bounds the API
 * accepts. The bounds and defaults are a copy of `PARAMS` in crates/core/src/jobs.rs, which the API checks. */
type RunParam =
  | { name: "full" | "force"; type: "flag" }
  | {
      name: "max_pages" | "batch";
      type: "count";
      min: number;
      max: number;
      fallback?: number;
    };
export const RUN_PARAMS: Partial<Record<Kind, RunParam[]>> = {
  incremental: [
    { name: "max_pages", type: "count", min: 1, max: 10000, fallback: 40 },
    { name: "full", type: "flag" },
  ],
  refresh: [
    { name: "batch", type: "count", min: 1, max: 5000, fallback: 1500 },
  ],
  sweep: [
    { name: "max_pages", type: "count", min: 1, max: 10000, fallback: 10000 },
  ],
  enrich: [{ name: "batch", type: "count", min: 1, max: 5000, fallback: 200 }],
  embed: [{ name: "batch", type: "count", min: 1, max: 256, fallback: 64 }],
  localize: [{ name: "force", type: "flag" }],
};

/** The Turnstile keys (admin/turnstile.rs `public`); the secret itself never leaves the server. */
export type Turnstile = {
  site_key: string | null;
  secret_set: boolean;
  secret_hint: string | null;
  from_env: { site_key: boolean; secret: boolean };
  /** the stored switch for sign-in and registration; it takes effect only while both keys are set */
  auth: boolean;
  strict_limits: boolean;
};

/** A guestbook message as moderation sees it (admin/guestbook.rs), hidden ones included. */
export type AdminGuestbookEntry = {
  id: number;
  nickname: string;
  body: string;
  status: GuestbookStatus;
  created_at: string;
  hidden_at: string | null;
};

/** The items AI processing gave up on (admin/enrichment.rs `list`): the newest first, at most 100 of `total`. */
export type GivenUpItems = {
  /** failures after which the worker stops trying an item */
  attempts: number;
  total: number;
  items: { id: number; title: string; author_name: string; failures: number }[];
};
