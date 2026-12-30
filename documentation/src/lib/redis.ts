import { Redis } from "@upstash/redis";

type CachedClient = {
  url: string;
  token: string;
  client: Redis;
};

let cached: CachedClient | null = null;

/**
 * Returns an Upstash Redis client configured from the current environment, or
 * null when the REST credentials are missing or invalid. Credentials are read
 * per call so builds and requests without Upstash configuration keep working.
 */
export function getRedis(): Redis | null {
  const url = process.env.UPSTASH_REDIS_REST_URL?.trim();
  const token = process.env.UPSTASH_REDIS_REST_TOKEN?.trim();
  if (!url || !token) return null;

  if (cached?.url === url && cached.token === token) {
    return cached.client;
  }

  try {
    const client = new Redis({ url, token, enableAutoPipelining: false });
    cached = { url, token, client };
    return client;
  } catch {
    cached = null;
    return null;
  }
}
