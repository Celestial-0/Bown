import { CodeBlock, Pre } from "fumadocs-ui/components/codeblock";
import {
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
} from "fumadocs-ui/components/ui/tabs";
import { ArrowRight } from "lucide-react";
import Link from "next/link";
import { bownVersion } from "@/lib/shared";

type OutputLine = {
  id: string;
  text: string;
  comment?: string;
};

type WorkflowStep = {
  id: string;
  indexLabel: string;
  command: string;
  summary: string;
  invocation: string;
  outputLabel: string;
  outputLines: readonly OutputLine[];
  docHref: string;
  docLabel: string;
};

const STEPS: readonly WorkflowStep[] = [
  {
    id: "init",
    indexLabel: "01 / 03",
    command: "bown init",
    summary: "Create a TOML configuration file for your executable.",
    invocation:
      'bown init --config project/bown-release.toml --name "Demo App" --app-version 1.2.3 --executable "release build/Demo.exe"',
    outputLabel: "project/bown-release.toml",
    outputLines: [
      { id: "i1", text: "schema_version = 1" },
      { id: "i2", text: 'target = "x86_64-pc-windows-msvc"' },
      { id: "i3", text: "" },
      { id: "i4", text: "[application]" },
      { id: "i5", text: 'name = "Demo App"' },
      { id: "i6", text: 'version = "1.2.3"' },
      { id: "i7", text: "" },
      { id: "i8", text: "[executable]" },
      { id: "i9", text: 'source = "release build/Demo.exe"' },
      { id: "i10", text: 'destination = "Demo.exe"' },
    ],
    docHref: "/docs/reference/init",
    docLabel: "init reference",
  },
  {
    id: "package",
    indexLabel: "02 / 03",
    command: "bown package",
    summary: "Create a ZIP archive and a separate JSON inventory.",
    invocation:
      "bown package --config project/bown-release.toml --output candidate",
    outputLabel: "candidate/",
    outputLines: [
      {
        id: "p1",
        text: "candidate.zip   ",
        comment: "# no compression, sorted ASCII paths, DOS date 1980-01-01",
      },
      {
        id: "p2",
        text: "inventory.json  ",
        comment: `# schema 1, producer bown ${bownVersion}, SHA-256 digests`,
      },
      { id: "p3", text: "" },
      { id: "p4", text: "", comment: "# artifact.signed = false" },
      {
        id: "p5",
        text: "",
        comment:
          "# Use a new directory. Bown includes only the files you list.",
      },
    ],
    docHref: "/docs/reference/package",
    docLabel: "package reference",
  },
  {
    id: "verify",
    indexLabel: "03 / 03",
    command: "bown verify",
    summary:
      "Check the archive against the inventory without extracting files.",
    invocation: "bown verify --inventory candidate/inventory.json",
    outputLabel: "read-only checks",
    outputLines: [
      {
        id: "v1",
        text: "archive    ",
        comment: "The SHA-256 digest and size match inventory.json.",
      },
      {
        id: "v2",
        text: "structure  ",
        comment: "ZIP headers agree. No compression or extra bytes.",
      },
      {
        id: "v3",
        text: "payload    ",
        comment: "Paths, executable, CRC-32 and SHA-256 values match.",
      },
      { id: "v4", text: "" },
      {
        id: "v5",
        text: "",
        comment:
          "# Exit code 0 indicates success. Exit code 2 indicates an error.",
      },
    ],
    docHref: "/docs/reference/verify",
    docLabel: "verify reference",
  },
];

export function WorkflowWorkbench() {
  return (
    <Tabs
      className="mt-10 grid grid-cols-1 items-start gap-6 lg:grid-cols-[19rem_minmax(0,1fr)] lg:gap-12"
      defaultValue="init"
    >
      <TabsList className="grid min-w-0 grid-cols-3 border-b border-border lg:grid-cols-1 lg:border-b-0 lg:border-l">
        {STEPS.map((step) => (
          <TabsTrigger
            className="group flex min-w-0 cursor-pointer flex-col items-center justify-center gap-1 whitespace-normal border-b-2 border-transparent px-2 py-3 text-center text-muted-foreground transition-colors duration-150 ease-out hover:bg-card hover:text-foreground focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring aria-selected:border-primary aria-selected:text-foreground lg:-ml-px lg:items-start lg:justify-start lg:border-b-0 lg:border-l-2 lg:px-5 lg:py-4 lg:text-left"
            key={step.id}
            value={step.id}
          >
            <span className="whitespace-nowrap font-mono text-[0.8125rem] font-medium text-foreground group-aria-selected:text-primary lg:text-sm">
              {step.command}
            </span>
            <span className="hidden text-sm leading-relaxed text-muted-foreground lg:block">
              {step.summary}
            </span>
          </TabsTrigger>
        ))}
      </TabsList>

      {STEPS.map((step) => (
        <TabsContent
          className="min-w-0 data-[inactive]:hidden"
          key={step.id}
          value={step.id}
        >
          <div className="overflow-hidden rounded-md border border-border bg-card text-card-foreground">
            <CodeBlock
              allowCopy
              className="my-0 rounded-none border-0 border-b border-border bg-background shadow-none"
              title={
                <span className="inline-flex items-center gap-2 font-mono text-xs">
                  <span className="font-medium text-primary tabular-nums">
                    {step.indexLabel}
                  </span>
                  <span aria-hidden="true" className="text-input">
                    /
                  </span>
                  <span className="text-muted-foreground">
                    {step.outputLabel}
                  </span>
                </span>
              }
              viewportProps={{ className: "px-4 py-3" }}
            >
              <Pre className="font-mono text-[0.8125rem] leading-relaxed text-foreground before:mr-2.5 before:select-none before:text-primary before:content-['$']">
                {step.invocation}
              </Pre>
            </CodeBlock>

            <pre className="m-0 overflow-x-auto px-4 py-4 font-mono text-[0.8125rem] leading-[1.68]">
              <code>
                {step.outputLines.map((line) => (
                  <span className="block" key={line.id}>
                    {line.text ? (
                      <span className="text-foreground">{line.text}</span>
                    ) : null}
                    {line.comment ? (
                      <span className="text-muted-foreground">
                        {line.comment}
                      </span>
                    ) : null}
                    {!line.text && !line.comment ? "\u00A0" : null}
                  </span>
                ))}
              </code>
            </pre>

            <div className="border-t border-border px-4 py-3">
              <Link
                className="group/link inline-flex items-center gap-1.5 text-sm font-medium text-foreground underline decoration-input underline-offset-4 transition-colors duration-120 hover:text-primary hover:decoration-primary focus-visible:rounded-xs focus-visible:outline-2 focus-visible:outline-offset-3 focus-visible:outline-ring"
                href={step.docHref}
              >
                <span>Read the {step.docLabel}</span>
                <ArrowRight
                  aria-hidden="true"
                  className="size-3.5 shrink-0 transition-transform duration-120 ease-out group-hover/link:translate-x-0.5 motion-reduce:transform-none"
                />
              </Link>
            </div>
          </div>
        </TabsContent>
      ))}
    </Tabs>
  );
}
