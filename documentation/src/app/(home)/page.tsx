import { Card, Cards } from "fumadocs-ui/components/card";
import { buttonVariants } from "fumadocs-ui/components/ui/button";
import { ArrowRight } from "lucide-react";
import Link from "next/link";
import { HeroInstallStrip } from "@/components/hero-install-strip";
import { SignalLattice } from "@/components/signal-lattice";
import { WorkflowWorkbench } from "@/components/workflow-workbench";
import { bownVersion } from "@/lib/shared";

const MANUAL_SECTIONS = [
  {
    href: "/docs/guides/getting-started",
    title: "Getting started",
    description: "Install Bown and prepare your first release candidate.",
  },
  {
    href: "/docs/reference",
    title: "CLI reference",
    description: "Commands, version-1 TOML fields, ZIP rules, and exit codes.",
  },
  {
    href: "/docs/project/status",
    title: "Current status",
    description:
      "Exact Windows x64 scope, constraints, and unimplemented areas.",
  },
  {
    href: "/docs/validation",
    title: "Validation records",
    description:
      "Checks tied to specific Bown artifacts and host environments.",
  },
] as const;

export default function HomePage() {
  return (
    <main className="w-full flex-1 bg-background text-foreground">
      <section
        aria-labelledby="hero-heading"
        className="flex items-center border-b border-border py-12 lg:min-h-[calc(100svh-3.5rem)] lg:py-20"
      >
        <div className="mx-auto grid w-[min(100%-2rem,76rem)] grid-cols-1 items-center gap-10 sm:w-[min(100%-3rem,76rem)] lg:grid-cols-[minmax(0,1.08fr)_minmax(0,0.92fr)] lg:gap-16">
          <div className="min-w-0">
            <h1
              className="m-0 animate-settle font-mono text-[clamp(2.2rem,3.7vw,3.35rem)] font-medium leading-[1.08] tracking-[-0.045em] text-foreground motion-reduce:animate-none"
              id="hero-heading"
            >
              <span className="block">Tools for building</span>
              <span className="block">
                with{" "}
                <span className="relative inline-flex items-baseline text-foreground after:absolute after:right-2 after:bottom-[0.04em] after:left-0 after:h-[2px] after:origin-left after:animate-underline-in after:bg-primary after:opacity-75 motion-reduce:after:animate-none">
                  GPUI
                  <span
                    aria-hidden="true"
                    className="ml-[0.12em] inline-block h-[0.8em] w-[0.14em] translate-y-[0.06em] animate-caret bg-primary motion-reduce:animate-none"
                  />
                </span>
              </span>
            </h1>

            <div
              className="mt-6 animate-settle border-l border-input pl-4.5 motion-reduce:animate-none"
              style={{ animationDelay: "60ms" }}
            >
              <p className="m-0 max-w-[44ch] text-[1.0625rem] font-medium leading-normal text-foreground text-pretty">
                A Rust developer toolkit for GPUI applications and ecosystem
                components.
              </p>
              <p className="mt-2 mb-0 max-w-[48ch] text-[0.9375rem] leading-relaxed text-muted-foreground text-pretty">
                Currently packages prebuilt Windows x64 builds into
                deterministic unsigned ZIP archives and verifies byte
                inventories offline.
              </p>
            </div>

            <div
              className="mt-7 flex animate-settle flex-col items-stretch gap-3 sm:flex-row sm:flex-wrap sm:items-center motion-reduce:animate-none"
              style={{ animationDelay: "120ms" }}
            >
              <Link
                className={buttonVariants({
                  variant: "primary",
                  className:
                    "group/cta min-h-10.5 rounded-sm bg-foreground px-4.5 font-mono text-[0.84rem] font-medium text-background transition-all duration-150 ease-out hover:-translate-y-px hover:bg-primary hover:text-primary-foreground active:translate-y-0 motion-reduce:transform-none",
                })}
                href="/docs/guides/getting-started"
              >
                <span>Get started</span>
                <ArrowRight
                  aria-hidden="true"
                  className="ml-1.5 size-4 shrink-0 transition-transform duration-120 ease-out group-hover/cta:translate-x-0.5 motion-reduce:transform-none"
                />
              </Link>
              <Link
                className={buttonVariants({
                  variant: "outline",
                  className:
                    "min-h-10.5 rounded-sm border-input bg-card px-4.5 font-mono text-[0.84rem] font-medium text-foreground transition-all duration-150 ease-out hover:-translate-y-px hover:border-foreground hover:bg-accent active:translate-y-0 motion-reduce:transform-none",
                })}
                href="/docs/project/status"
              >
                <span>Current support</span>
              </Link>
            </div>

            <div
              className="animate-settle motion-reduce:animate-none"
              style={{ animationDelay: "170ms" }}
            >
              <HeroInstallStrip />
            </div>

            <dl
              className="mt-6 mb-0 grid animate-settle grid-cols-1 border-t border-border sm:grid-cols-3 motion-reduce:animate-none"
              style={{ animationDelay: "220ms" }}
            >
              <div className="-mt-px min-w-0 border-t-2 border-transparent py-3 pr-3.5 transition-colors duration-120 hover:border-t-primary sm:pt-3.5 sm:pb-0">
                <dt className="font-mono text-[0.72rem] leading-snug text-muted-foreground">
                  Manual version
                </dt>
                <dd className="mt-1 text-[0.8rem] leading-snug text-foreground tabular-nums">
                  <code className="font-mono text-[0.76rem]">
                    {bownVersion}
                  </code>
                  <span aria-hidden="true" className="mx-1 text-input">
                    ·
                  </span>
                  <code className="font-mono text-[0.76rem]">win-x64</code>
                </dd>
              </div>
              <div className="-mt-px min-w-0 border-t border-border py-3 pr-3.5 transition-colors duration-120 hover:border-t-primary sm:border-t-2 sm:border-t-transparent sm:border-l sm:border-l-border sm:pt-3.5 sm:pb-0 sm:pl-3.5">
                <dt className="font-mono text-[0.72rem] leading-snug text-muted-foreground">
                  Commands
                </dt>
                <dd className="mt-1 text-[0.8rem] leading-snug text-foreground tabular-nums">
                  <code className="font-mono text-[0.76rem]">init</code>
                  <span aria-hidden="true" className="mx-1 text-input">
                    /
                  </span>
                  <code className="font-mono text-[0.76rem]">package</code>
                  <span aria-hidden="true" className="mx-1 text-input">
                    /
                  </span>
                  <code className="font-mono text-[0.76rem]">verify</code>
                </dd>
              </div>
              <div className="-mt-px min-w-0 border-t border-border py-3 transition-colors duration-120 hover:border-t-primary sm:border-t-2 sm:border-t-transparent sm:border-l sm:border-l-border sm:pt-3.5 sm:pb-0 sm:pl-3.5">
                <dt className="font-mono text-[0.72rem] leading-snug text-muted-foreground">
                  Output
                </dt>
                <dd className="mt-1 text-[0.8rem] leading-snug text-foreground">
                  Unsigned ZIP + JSON inventory
                </dd>
              </div>
            </dl>
          </div>

          <div
            className="min-w-0 animate-settle motion-reduce:animate-none"
            style={{ animationDelay: "90ms" }}
          >
            <SignalLattice />
          </div>
        </div>
      </section>

      <section
        aria-labelledby="workflow-heading"
        className="border-b border-border py-16 lg:py-24"
      >
        <div className="mx-auto w-[min(100%-2rem,76rem)] sm:w-[min(100%-3rem,76rem)]">
          <div className="max-w-[44rem]">
            <h2
              className="m-0 max-w-[28ch] font-mono text-[clamp(1.5rem,2.5vw,2.15rem)] font-medium leading-[1.15] tracking-[-0.035em] text-balance text-foreground"
              id="workflow-heading"
            >
              An explicit three-step local workflow.
            </h2>
            <p className="mt-4 mb-0 max-w-[56ch] text-base leading-relaxed text-muted-foreground text-pretty">
              Supply an executable you already built and declare every runtime
              file it needs. Bown writes deterministic archives and checks
              recorded bytes offline.
            </p>
          </div>
          <WorkflowWorkbench />
        </div>
      </section>

      <section
        aria-labelledby="boundaries-heading"
        className="bg-card py-16 text-card-foreground lg:py-24"
      >
        <div className="mx-auto grid w-[min(100%-2rem,76rem)] grid-cols-1 items-start gap-10 sm:w-[min(100%-3rem,76rem)] lg:grid-cols-2 lg:gap-16">
          <div className="min-w-0">
            <h2
              className="m-0 max-w-[28ch] font-mono text-[clamp(1.5rem,2.5vw,2.15rem)] font-medium leading-[1.15] tracking-[-0.035em] text-balance text-foreground"
              id="boundaries-heading"
            >
              Integrity is not authentication.
            </h2>
            <p className="mt-4 mb-0 max-w-[52ch] text-base leading-relaxed text-muted-foreground text-pretty">
              <code className="rounded-sm border border-border bg-background px-1.5 py-0.5 font-mono text-[0.85em] text-foreground">
                bown verify
              </code>{" "}
              checks that the ZIP archive matches its supplied inventory without
              extracting or executing files. Because both files are unsigned and
              can be replaced together, a passing check does not prove publisher
              identity or show that the app runs.
            </p>
            <div className="mt-8 border-t border-border pt-6">
              <h3 className="m-0 text-base font-semibold text-foreground">
                Future and exploratory
              </h3>
              <p className="mt-2 mb-4 max-w-[52ch] text-[0.9375rem] leading-relaxed text-muted-foreground text-pretty">
                Other platforms, signing, installers, authenticated updates,
                publishing, a component registry, and an agent-generated UI
                runtime are not available in Bown {bownVersion}.
              </p>
              <Link
                className="group/link inline-flex items-center gap-1.5 text-sm font-medium text-foreground underline decoration-input underline-offset-4 transition-colors duration-120 hover:text-primary hover:decoration-primary focus-visible:rounded-xs focus-visible:outline-2 focus-visible:outline-offset-3 focus-visible:outline-ring"
                href="/docs/project/roadmap"
              >
                <span>Read the roadmap</span>
                <ArrowRight
                  aria-hidden="true"
                  className="size-3.5 shrink-0 transition-transform duration-120 ease-out group-hover/link:translate-x-0.5 motion-reduce:transform-none"
                />
              </Link>
            </div>
          </div>

          <Cards className="grid-cols-1 gap-3 sm:grid-cols-2">
            {MANUAL_SECTIONS.map((item) => (
              <Card
                className="rounded-md border-border bg-background transition-colors duration-150 hover:border-input"
                description={item.description}
                href={item.href}
                key={item.href}
                title={
                  <span className="font-mono text-[0.9375rem] font-medium">
                    {item.title}
                  </span>
                }
              />
            ))}
          </Cards>
        </div>
      </section>
    </main>
  );
}
