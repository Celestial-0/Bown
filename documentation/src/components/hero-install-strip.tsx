"use client";

import { CodeBlock, Pre } from "fumadocs-ui/components/codeblock";

const INSTALL_CMD = "cargo install --path workspace/bown --locked";

export function HeroInstallStrip() {
  return (
    <CodeBlock
      allowCopy
      className="my-0 mt-6 rounded-sm border-border bg-card shadow-none"
      title="Install from the repository root"
      viewportProps={{ className: "px-3.5 py-2.5" }}
    >
      <Pre className="w-full whitespace-pre-wrap font-mono text-[0.8125rem] leading-relaxed text-foreground before:mr-2 before:select-none before:text-primary before:content-['$']">
        {INSTALL_CMD}
      </Pre>
    </CodeBlock>
  );
}
