"use client";
// Crawler history: the API's last 100 jobs, filtered by kind and status in the browser, with the filters in the
// URL (?kind=&status=) so a view can be shared and Back restores it. status=unresolved, the overview tile's link,
// lists the newest 100 unresolved failed runs the API picks over the tile's 30 days instead, and their total
// (history-filter.ts). Rows are the Astryx template
// incident-console's (@astryxdesign/cli assets/templates/pages/incident-console/page.tsx:347-380: List with dividers, a status Token and
// a relative Timestamp at the end, the row opens the details), and its EmptyState (:325-332) when nothing is
// left. The filter Selectors sit above the list, as table-filter keeps its controls over the table.

import { EmptyState } from "@astryxdesign/core/EmptyState";
import { Icon } from "@astryxdesign/core/Icon";
import { HStack, StackItem } from "@astryxdesign/core/Layout";
import { List, ListItem } from "@astryxdesign/core/List";
import { Selector } from "@astryxdesign/core/Selector";
import { Spinner } from "@astryxdesign/core/Spinner";
import { Text } from "@astryxdesign/core/Text";
import { Timestamp } from "@astryxdesign/core/Timestamp";
import { Inbox } from "lucide-react";
import { usePathname, useRouter, useSearchParams } from "next/navigation";
import { useState } from "react";
import { jobDuration } from "./format";
import {
  ALL,
  countLine,
  jobsPath,
  matches,
  UNRESOLVED,
} from "./history-filter";
import { JobLog } from "./job-log";
import { JobStatusToken } from "./job-status";
import { JobsFrame } from "./jobs-frame";
import { useAdminT } from "./messages";
import { KINDS, STATUSES } from "./types";
import { useJobs } from "./use-jobs";

function JobList() {
  const t = useAdminT();
  const router = useRouter();
  const path = usePathname();
  const query = useSearchParams();
  const kind = query.get("kind") ?? ALL;
  const status = query.get("status") ?? ALL;
  const unresolved = status === UNRESOLVED;
  const { jobs, total } = useJobs(jobsPath(status));
  const [logId, setLogId] = useState<number>();

  const filter = (name: "kind" | "status", value: string) => {
    const next = new URLSearchParams(query);
    if (value === ALL) next.delete(name);
    else next.set(name, value);
    const qs = next.toString();
    router.replace(qs ? `${path}?${qs}` : path, { scroll: false });
  };

  const rows = jobs?.filter((j) => matches(j, kind, status));
  const all = { value: ALL, label: t("history.all") };

  return (
    <>
      <HStack gap={2} vAlign="end" wrap="wrap">
        <Selector
          label={t("history.kind")}
          size="sm"
          variant="secondary"
          value={kind}
          options={[
            all,
            ...KINDS.map((k) => ({ value: k, label: t(`kind.${k}`) })),
          ]}
          onChange={(v) => filter("kind", v)}
        />
        <Selector
          label={t("history.status")}
          size="sm"
          variant="secondary"
          value={status}
          options={[
            all,
            { value: UNRESOLVED, label: t("history.unresolved") },
            ...STATUSES.map((s) => ({ value: s, label: t(`status.${s}`) })),
          ]}
          onChange={(v) => filter("status", v)}
        />
        <StackItem size="fill" />
        {jobs && (
          <Text type="supporting" color="secondary">
            {countLine(t, rows?.length ?? 0, jobs.length, unresolved, total)}
          </Text>
        )}
      </HStack>
      {!rows ? (
        <Spinner label={t("jobs.history")} />
      ) : rows.length === 0 ? (
        <EmptyState
          title={
            jobs?.length
              ? t("history.noMatch")
              : t(unresolved ? "history.noUnresolved" : "history.empty")
          }
          icon={<Icon icon={Inbox} size="lg" />}
        />
      ) : (
        <List density="compact" hasDividers edge="outset">
          {rows.map((j) => (
            <ListItem
              key={j.id}
              label={`#${j.id} ${t(`kind.${j.kind}`)}`}
              description={[
                j.error ?? j.message,
                jobDuration(j, t),
                j.created_by,
              ]
                .filter(Boolean)
                .join(" · ")}
              endContent={
                <HStack gap={3} vAlign="center">
                  <JobStatusToken status={j.status} />
                  <Timestamp
                    value={j.created_at}
                    format="relative"
                    color="secondary"
                  />
                </HStack>
              }
              onClick={() => setLogId(j.id)}
            />
          ))}
        </List>
      )}
      {logId !== undefined && (
        <JobLog id={logId} onClose={() => setLogId(undefined)} />
      )}
    </>
  );
}

export function History() {
  return (
    <JobsFrame tab="history">
      <JobList />
    </JobsFrame>
  );
}
