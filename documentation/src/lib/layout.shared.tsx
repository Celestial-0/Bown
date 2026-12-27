import type { BaseLayoutProps } from "fumadocs-ui/layouts/shared";
import { BownMark } from "@/components/bown-mark";
import { appName, bownVersion } from "./shared";

export function baseOptions(): BaseLayoutProps {
  return {
    nav: {
      title: (
        <span className="group/brand inline-flex items-center gap-2.5 text-foreground">
          <BownMark className="size-7 shrink-0" />
          <span className="inline-flex items-start gap-0.5 font-mono text-xl font-semibold leading-none tracking-[-0.03em]">
            <span>{appName}</span>
            <sup className="relative top-[-0.18em] font-mono text-[0.625rem] font-medium leading-none tracking-[0.01em] text-muted-foreground tabular-nums transition-colors duration-200 ease-out group-hover/brand:text-primary">
              {bownVersion}
            </sup>
          </span>
        </span>
      ),
    },
    links: [
      { text: "Guides", url: "/docs/guides", active: "nested-url", on: "nav" },
      {
        text: "Reference",
        url: "/docs/reference",
        active: "nested-url",
        on: "nav",
      },
      {
        text: "Status",
        url: "/docs/project/status",
        active: "nested-url",
        on: "nav",
      },
    ],
  };
}
