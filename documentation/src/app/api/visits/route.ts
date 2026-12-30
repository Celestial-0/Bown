import { type NextRequest, NextResponse } from "next/server";
import { getRedis } from "@/lib/redis";
import {
  VISITOR_COOKIE_MAX_AGE,
  VISITOR_COOKIE_NAME,
  VISITORS_KEY,
  VISITS_KEY,
} from "@/lib/visits";

export const dynamic = "force-dynamic";

const NO_STORE_HEADERS = { "Cache-Control": "no-store" } as const;
const UUID_PATTERN =
  /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

function unavailable() {
  return NextResponse.json(
    { error: "unavailable" },
    { status: 503, headers: NO_STORE_HEADERS },
  );
}

function toCount(value: unknown): number {
  if (value === null || value === undefined) return 0;

  let count = Number.NaN;
  if (typeof value === "number") {
    count = value;
  } else if (typeof value === "string" && /^(?:0|[1-9]\d*)$/.test(value)) {
    count = Number(value);
  }

  if (!Number.isSafeInteger(count) || count < 0) {
    throw new Error("Invalid counter value");
  }
  return count;
}

function isSecureRequest(request: NextRequest): boolean {
  const forwardedProto = request.headers
    .get("x-forwarded-proto")
    ?.split(",")[0]
    ?.trim()
    .toLowerCase();
  return forwardedProto === "https" || request.nextUrl.protocol === "https:";
}

export async function GET() {
  try {
    const redis = getRedis();
    if (!redis) return unavailable();

    const [storedVisits, storedVisitors] = await Promise.all([
      redis.get(VISITS_KEY),
      redis.pfcount(VISITORS_KEY),
    ]);

    return NextResponse.json(
      { visits: toCount(storedVisits), visitors: toCount(storedVisitors) },
      { headers: NO_STORE_HEADERS },
    );
  } catch {
    return unavailable();
  }
}

export async function POST(request: NextRequest) {
  try {
    const redis = getRedis();
    if (!redis) return unavailable();

    const cookieValue = request.cookies.get(VISITOR_COOKIE_NAME)?.value;
    const existingVisitor =
      cookieValue && UUID_PATTERN.test(cookieValue)
        ? cookieValue.toLowerCase()
        : null;
    const visitorId = existingVisitor ?? crypto.randomUUID();

    const visits = toCount(await redis.incr(VISITS_KEY));
    await redis.pfadd(VISITORS_KEY, visitorId);
    const visitors = toCount(await redis.pfcount(VISITORS_KEY));

    const response = NextResponse.json(
      { visits, visitors },
      { headers: NO_STORE_HEADERS },
    );

    if (!existingVisitor) {
      response.cookies.set({
        name: VISITOR_COOKIE_NAME,
        value: visitorId,
        httpOnly: true,
        sameSite: "lax",
        path: "/",
        maxAge: VISITOR_COOKIE_MAX_AGE,
        secure: isSecureRequest(request),
      });
    }

    return response;
  } catch {
    return unavailable();
  }
}
