/**
 * Local date/time display tests (Part 5).
 *
 * Run: `node scripts/dates-test.mts` from the repo root.
 *
 * Node reads TZ at process start, so each case runs in a child
 * process with TZ set (`--probe <iso>` mode prints the formatted
 * values as JSON). Cases cover UTC-to-local conversion, the
 * spring-forward and fall-back DST transitions, dates near local
 * midnight (where a wrong timezone would move the calendar day),
 * and timezone-less stored strings (treated as UTC by parseStored).
 *
 * The script imports src/lib/dates.ts directly — Node 24 runs
 * .ts with type stripping, and dates.ts uses erasable syntax only.
 */

import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import {
  formatDate,
  formatDateTime,
  formatTime,
  localDayKey,
} from "../src/lib/dates.ts";

const self = fileURLToPath(import.meta.url);

if (process.argv[2] === "--probe") {
  const iso = process.argv[3] ?? "";
  // One JSON line: the parent compares it against expectations.
  console.log(
    JSON.stringify({
      dateTime: formatDateTime(iso),
      date: formatDate(iso),
      time: formatTime(iso),
      dayKey: localDayKey(iso),
    }),
  );
  process.exit(0);
}

interface ProbeCase {
  name: string;
  tz: string;
  iso: string;
  expect: {
    dateTime: string;
    date: string;
    time: string;
    dayKey: string;
  };
}

const cases: ProbeCase[] = [
  {
    name: "UTC instant renders in local time (New York, winter)",
    tz: "America/New_York",
    iso: "2026-12-04T20:00:00Z",
    expect: {
      dateTime: "Dec 4, 2026, 3:00 PM",
      date: "Dec 4, 2026",
      time: "3:00 PM",
      dayKey: "2026-12-04",
    },
  },
  {
    name: "UTC instant renders in local time (Los Angeles, winter)",
    tz: "America/Los_Angeles",
    iso: "2026-12-04T20:00:00Z",
    expect: {
      dateTime: "Dec 4, 2026, 12:00 PM",
      date: "Dec 4, 2026",
      time: "12:00 PM",
      dayKey: "2026-12-04",
    },
  },
  {
    name: "DST spring-forward 2026-03-08: 07:30Z is 3:30 AM EDT (02:30 does not exist)",
    tz: "America/New_York",
    iso: "2026-03-08T07:30:00Z",
    expect: {
      dateTime: "Mar 8, 2026, 3:30 AM",
      date: "Mar 8, 2026",
      time: "3:30 AM",
      dayKey: "2026-03-08",
    },
  },
  {
    name: "DST fall-back 2026-11-01: 05:30Z is 1:30 AM EDT (first occurrence)",
    tz: "America/New_York",
    iso: "2026-11-01T05:30:00Z",
    expect: {
      dateTime: "Nov 1, 2026, 1:30 AM",
      date: "Nov 1, 2026",
      time: "1:30 AM",
      dayKey: "2026-11-01",
    },
  },
  {
    name: "DST fall-back 2026-11-01: 06:30Z is 1:30 AM EST (second occurrence)",
    tz: "America/New_York",
    iso: "2026-11-01T06:30:00Z",
    expect: {
      dateTime: "Nov 1, 2026, 1:30 AM",
      date: "Nov 1, 2026",
      time: "1:30 AM",
      dayKey: "2026-11-01",
    },
  },
  {
    name: "Near local midnight: 04:59Z is still Dec 4 in New York",
    tz: "America/New_York",
    iso: "2026-12-05T04:59:00Z",
    expect: {
      dateTime: "Dec 4, 2026, 11:59 PM",
      date: "Dec 4, 2026",
      time: "11:59 PM",
      dayKey: "2026-12-04",
    },
  },
  {
    name: "Near local midnight: 05:00Z is Dec 5 in New York",
    tz: "America/New_York",
    iso: "2026-12-05T05:00:00Z",
    expect: {
      dateTime: "Dec 5, 2026, 12:00 AM",
      date: "Dec 5, 2026",
      time: "12:00 AM",
      dayKey: "2026-12-05",
    },
  },
  {
    name: "Timezone-less stored string is treated as UTC, not local time",
    tz: "America/New_York",
    iso: "2026-12-04T20:00:00",
    expect: {
      dateTime: "Dec 4, 2026, 3:00 PM",
      date: "Dec 4, 2026",
      time: "3:00 PM",
      dayKey: "2026-12-04",
    },
  },
  {
    name: "Timezone-less string with a space separator is treated as UTC",
    tz: "America/Los_Angeles",
    iso: "2026-12-04 20:00:00",
    expect: {
      dateTime: "Dec 4, 2026, 12:00 PM",
      date: "Dec 4, 2026",
      time: "12:00 PM",
      dayKey: "2026-12-04",
    },
  },
  {
    name: "An explicit +05:30 offset is honoured as written",
    tz: "America/New_York",
    iso: "2026-12-04T20:00:00+05:30",
    expect: {
      dateTime: "Dec 4, 2026, 9:30 AM",
      date: "Dec 4, 2026",
      time: "9:30 AM",
      dayKey: "2026-12-04",
    },
  },
];

let failures = 0;
for (const c of cases) {
  const child = spawnSync(process.execPath, [self, "--probe", c.iso], {
    env: { ...process.env, TZ: c.tz },
    encoding: "utf8",
  });
  if (child.status !== 0) {
    console.log(`FAIL ${c.name}\n  probe failed: ${child.stderr.trim()}`);
    failures++;
    continue;
  }
  const got = JSON.parse(child.stdout.trim());
  const mismatches = (Object.keys(c.expect) as (keyof typeof c.expect)[]).filter(
    (k) => got[k] !== c.expect[k],
  );
  if (mismatches.length === 0) {
    console.log(`ok ${c.name}`);
  } else {
    failures++;
    console.log(`FAIL ${c.name}`);
    for (const k of mismatches) {
      console.log(`  ${k}: expected ${JSON.stringify(c.expect[k])}, got ${JSON.stringify(got[k])}`);
    }
  }
}

if (failures > 0) {
  console.log(`\n${failures} of ${cases.length} date cases failed.`);
  process.exit(1);
}
console.log(`\nAll ${cases.length} date cases passed.`);
