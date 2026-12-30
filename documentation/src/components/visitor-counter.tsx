"use client";

import { useEffect, useState } from "react";

type Counts = {
  visits: number;
  visitors: number;
};

const COUNTED_MARKER = "bown_visits_counted";
const numberFormat = new Intl.NumberFormat("en-US");

let pageLoadRequest: Promise<Counts | null> | null = null;

function hasCountedMarker(): boolean {
  try {
    return window.sessionStorage.getItem(COUNTED_MARKER) === "1";
  } catch {
    return false;
  }
}

function setCountedMarker(): void {
  try {
    window.sessionStorage.setItem(COUNTED_MARKER, "1");
  } catch {
    // Storage can be blocked; the counts still render for this page load.
  }
}

function parseCounts(value: unknown): Counts | null {
  if (typeof value !== "object" || value === null) return null;

  const { visits, visitors } = value as Record<string, unknown>;
  if (
    typeof visits !== "number" ||
    typeof visitors !== "number" ||
    !Number.isSafeInteger(visits) ||
    !Number.isSafeInteger(visitors) ||
    visits < 0 ||
    visitors < 0
  ) {
    return null;
  }

  return { visits, visitors };
}

async function requestCounts(): Promise<Counts | null> {
  const counted = hasCountedMarker();

  try {
    const response = await fetch("/api/visits", {
      method: counted ? "GET" : "POST",
      credentials: "same-origin",
      cache: "no-store",
    });
    if (!response.ok) return null;

    const counts = parseCounts(await response.json());
    if (!counts) return null;

    if (!counted) setCountedMarker();
    return counts;
  } catch {
    return null;
  }
}

function loadCounts(): Promise<Counts | null> {
  if (!pageLoadRequest) {
    pageLoadRequest = requestCounts();
  }
  return pageLoadRequest;
}

function Metric({
  value,
  singular,
  plural,
}: {
  value: number;
  singular: string;
  plural: string;
}) {
  return (
    <p className="min-w-0">
      <span className="block font-mono text-[1.0625rem] font-medium leading-none tracking-[-0.02em] text-fd-foreground tabular-nums">
        {numberFormat.format(value)}
      </span>{" "}
      <span className="mt-2 block text-[0.6875rem] leading-4 text-fd-muted-foreground">
        {value === 1 ? singular : plural}
      </span>
    </p>
  );
}

export function VisitorCounter() {
  const [counts, setCounts] = useState<Counts | null>(null);

  useEffect(() => {
    let active = true;
    void loadCounts().then((result) => {
      if (active) setCounts(result);
    });
    return () => {
      active = false;
    };
  }, []);

  if (!counts) return null;

  return (
    <div className="mt-6 px-2">
      <div className="grid grid-cols-2 gap-x-5">
        <Metric value={counts.visits} singular="visit" plural="visits" />
        <Metric
          value={counts.visitors}
          singular="unique visitor"
          plural="unique visitors"
        />
      </div>
    </div>
  );
}
