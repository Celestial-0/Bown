"use client";

import { Pause, Play } from "lucide-react";
import Link from "next/link";
import { type PointerEvent, useRef, useState } from "react";

// Five symmetric 5-bar cadence groups centered on x = 300.
const CADENCE_X = [
  59, 75, 83, 101, 109, 167, 183, 191, 209, 217, 275, 291, 300, 317, 325, 383,
  399, 407, 425, 433, 491, 507, 515, 533, 541,
];

// Exact mathematical intersections of cadence lines with the primary cubic curve:
// M 0 180 C 100 112, 200 112, 300 180 S 500 248, 600 180
const NODES = [
  { cx: 109, cy: 132.8 },
  { cx: 209, cy: 136.9 },
  { cx: 300, cy: 180 },
  { cx: 407, cy: 226.8 },
  { cx: 507, cy: 223.6 },
];

// Exact y(x) on the primary harmonic Bezier:
// x in [0, 300]: y = 180 - 204 * t * (1 - t), t = x / 300
// x in [300, 600]: y = 180 + 204 * t * (1 - t), t = (x - 300) / 300
function primaryWaveY(x: number): number {
  const clamped = Math.max(0, Math.min(600, x));
  if (clamped <= 300) {
    const t = clamped / 300;
    return 180 - 204 * t * (1 - t);
  }
  const t = (clamped - 300) / 300;
  return 180 + 204 * t * (1 - t);
}

export function SignalLattice() {
  const [paused, setPaused] = useState(false);
  const svgRef = useRef<SVGSVGElement | null>(null);
  const probeGroupRef = useRef<SVGGElement | null>(null);
  const probeLineRef = useRef<SVGLineElement | null>(null);
  const probeDotRef = useRef<SVGCircleElement | null>(null);
  const probeRingRef = useRef<SVGCircleElement | null>(null);

  function handlePointerMove(event: PointerEvent<HTMLAnchorElement>) {
    if (event.pointerType === "touch") return;
    const svg = svgRef.current;
    const group = probeGroupRef.current;
    const line = probeLineRef.current;
    const dot = probeDotRef.current;
    const ring = probeRingRef.current;
    if (!svg || !group || !line || !dot || !ring) return;

    const rect = svg.getBoundingClientRect();
    if (rect.width <= 0) return;

    const x = Math.max(
      28,
      Math.min(572, ((event.clientX - rect.left) / rect.width) * 600),
    );
    const y = primaryWaveY(x);

    line.setAttribute("x1", x.toFixed(1));
    line.setAttribute("x2", x.toFixed(1));
    dot.setAttribute("cx", x.toFixed(1));
    dot.setAttribute("cy", y.toFixed(1));
    ring.setAttribute("cx", x.toFixed(1));
    ring.setAttribute("cy", y.toFixed(1));
    group.setAttribute("data-active", "true");
  }

  function handlePointerLeave() {
    probeGroupRef.current?.setAttribute("data-active", "false");
  }

  const playState = paused ? "paused" : "running";

  return (
    <div className="relative rounded-md border border-border bg-card text-foreground shadow-xs transition-colors duration-200 ease-out hover:border-input focus-within:border-input">
      <Link
        aria-label="Open the Getting Started guide. Focus the artwork to bring the sine lattice into focus."
        className="bown-artwork group/art block overflow-hidden rounded-[inherit] text-foreground no-underline focus-visible:outline-2 focus-visible:outline-offset-3 focus-visible:outline-ring"
        href="/docs/guides/getting-started"
        onPointerLeave={handlePointerLeave}
        onPointerMove={handlePointerMove}
      >
        <svg
          aria-hidden="true"
          className="block aspect-5/3 h-auto w-full"
          fill="none"
          preserveAspectRatio="xMidYMid slice"
          ref={svgRef}
          viewBox="0 0 600 360"
        >
          <defs>
            <linearGradient id="bown-edge-fade" x1="0" x2="1" y1="0" y2="0">
              <stop offset="0%" stopColor="white" stopOpacity="0" />
              <stop offset="14%" stopColor="white" stopOpacity="1" />
              <stop offset="86%" stopColor="white" stopOpacity="1" />
              <stop offset="100%" stopColor="white" stopOpacity="0" />
            </linearGradient>
            <linearGradient id="bown-vert-fade" x1="0" x2="0" y1="0" y2="1">
              <stop offset="0%" stopColor="white" stopOpacity="0" />
              <stop offset="18%" stopColor="white" stopOpacity="1" />
              <stop offset="82%" stopColor="white" stopOpacity="1" />
              <stop offset="100%" stopColor="white" stopOpacity="0" />
            </linearGradient>
            <mask id="bown-cadence-mask">
              <rect
                fill="url(#bown-edge-fade)"
                height="360"
                width="600"
                x="0"
                y="0"
              />
            </mask>
            <mask id="bown-bars-v-mask">
              <rect
                fill="url(#bown-vert-fade)"
                height="360"
                width="600"
                x="0"
                y="0"
              />
            </mask>
          </defs>

          {/* Corner architectural registration hairlines */}
          <g
            className="opacity-35 transition-opacity duration-200 ease-out group-hover/art:opacity-65 group-focus/art:opacity-65 group-focus-visible/art:opacity-65"
            stroke="currentColor"
          >
            <path d="M16 24V16H24" strokeWidth="1" />
            <path d="M576 16H584V24" strokeWidth="1" />
            <path d="M16 336V344H24" strokeWidth="1" />
            <path d="M576 344H584V336" strokeWidth="1" />
          </g>

          {/* Quiet rhythmic barcode cadence echoing the Bown mark */}
          <g
            className="opacity-14 transition-opacity duration-200 ease-out group-hover/art:opacity-5 group-focus/art:opacity-5 group-focus-visible/art:opacity-5"
            mask="url(#bown-bars-v-mask)"
            stroke="currentColor"
          >
            {CADENCE_X.map((x, idx) => (
              <line
                key={x}
                strokeWidth={idx % 5 === 2 ? "1.5" : "1"}
                x1={x}
                x2={x}
                y1="28"
                y2="332"
              />
            ))}
          </g>

          {/* Baseline reference axis */}
          <line
            className="opacity-20"
            stroke="currentColor"
            strokeDasharray="2 6"
            strokeWidth="1"
            x1="28"
            x2="572"
            y1="180"
            y2="180"
          />

          {/* Three calm harmonic curves (secondary + primary) */}
          <g mask="url(#bown-cadence-mask)" stroke="currentColor">
            <path
              className="opacity-24 transition-opacity duration-200 ease-out group-hover/art:opacity-55 group-focus/art:opacity-55 group-focus-visible/art:opacity-55"
              d="M 0 180 C 100 76, 200 76, 300 180 S 500 284, 600 180"
              strokeWidth="1"
            />
            <path
              className="opacity-24 transition-opacity duration-200 ease-out group-hover/art:opacity-55 group-focus/art:opacity-55 group-focus-visible/art:opacity-55"
              d="M 0 180 C 100 284, 200 284, 300 180 S 500 76, 600 180"
              strokeWidth="1"
            />
            <path
              className="opacity-62 transition-opacity duration-200 ease-out group-hover/art:opacity-95 group-focus/art:opacity-95 group-focus-visible/art:opacity-95"
              d="M 0 180 C 100 112, 200 112, 300 180 S 500 248, 600 180"
              strokeWidth="1.35"
            />
          </g>

          {/* Micro-animated precision signal trace along the primary harmonic */}
          <g mask="url(#bown-cadence-mask)">
            <path
              className="animate-signal-flow stroke-primary opacity-90 motion-reduce:animate-none"
              d="M 0 180 C 100 112, 200 112, 300 180 S 500 248, 600 180"
              pathLength={600}
              strokeDasharray="54 546"
              strokeLinecap="round"
              strokeWidth="1.75"
              style={{ animationPlayState: playState }}
            />
            <path
              className="animate-signal-echo stroke-foreground opacity-35 motion-reduce:animate-none"
              d="M 0 180 C 100 284, 200 284, 300 180 S 500 76, 600 180"
              pathLength={600}
              strokeDasharray="32 568"
              strokeLinecap="round"
              strokeWidth="1.15"
              style={{ animationPlayState: playState }}
            />
          </g>

          {/* Center origin reticle */}
          <circle
            className="origin-center transform-fill stroke-primary opacity-28 transition-[opacity,transform] duration-200 ease-out group-hover/art:scale-120 group-hover/art:opacity-75 group-focus/art:scale-120 group-focus/art:opacity-75 group-focus-visible/art:scale-120 group-focus-visible/art:opacity-75 motion-reduce:transform-none"
            cx="300"
            cy="180"
            r="9"
            strokeWidth="1"
          />

          {/* Exact harmonic intersection nodes */}
          <g>
            {NODES.map((node, index) => (
              <circle
                className="animate-node-pulse fill-primary opacity-38 motion-reduce:animate-none"
                cx={node.cx}
                cy={node.cy}
                key={node.cx}
                r="2.4"
                style={{
                  animationDelay: `${index * 0.58}s`,
                  animationPlayState: playState,
                }}
              />
            ))}
          </g>

          {/* Pointer-tracked curve probe (zero React re-renders per frame) */}
          <g
            className="pointer-events-none opacity-0 transition-opacity duration-120 ease-out data-[active=true]:opacity-100 motion-reduce:hidden"
            data-active="false"
            ref={probeGroupRef}
          >
            <line
              className="stroke-primary opacity-38"
              ref={probeLineRef}
              strokeDasharray="2 4"
              strokeWidth="1"
              x1="300"
              x2="300"
              y1="36"
              y2="324"
            />
            <circle
              className="stroke-primary opacity-65"
              cx="300"
              cy="180"
              r="6.5"
              ref={probeRingRef}
              strokeWidth="1"
            />
            <circle
              className="fill-primary"
              cx="300"
              cy="180"
              r="2.6"
              ref={probeDotRef}
            />
          </g>
        </svg>
      </Link>

      <button
        aria-label={paused ? "Resume lattice motion" : "Pause lattice motion"}
        aria-pressed={paused}
        className="absolute right-3 bottom-3 inline-flex size-8 cursor-pointer items-center justify-center rounded-sm border border-border bg-background text-muted-foreground transition-colors duration-120 ease-out hover:border-input hover:bg-accent hover:text-foreground focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring motion-reduce:hidden"
        onClick={() => setPaused((prev) => !prev)}
        title={paused ? "Resume motion" : "Pause motion"}
        type="button"
      >
        {paused ? (
          <Play aria-hidden="true" className="size-3.5" />
        ) : (
          <Pause aria-hidden="true" className="size-3.5" />
        )}
      </button>
    </div>
  );
}
