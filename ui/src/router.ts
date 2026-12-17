import { useSyncExternalStore } from "react";

import type { RoutePath } from "./contracts.js";

export interface AppLocation {
  readonly page: RoutePath;
  readonly sessionId: string | null;
  readonly toolName: string | null;
}

const VALID_ROUTES = new Set<RoutePath>([
  "/onboarding",
  "/dashboard",
  "/sessions",
  "/metrics",
  "/inventory",
  "/health",
  "/data",
  "/settings",
]);

/** The page that stays on screen while it holds unsaved work. */
let heldHash: string | null = null;

function hashValue(): string {
  return heldHash ?? globalThis.location?.hash.slice(1) ?? "";
}

function subscribe(listener: () => void): () => void {
  globalThis.addEventListener?.("hashchange", listener);
  return () => globalThis.removeEventListener?.("hashchange", listener);
}

function parseLocation(hash: string): AppLocation {
  const normalized = hash.startsWith("/") ? hash : `/${hash}`;
  if (
    normalized.startsWith("/sessions/") &&
    normalized.length > "/sessions/".length
  ) {
    return {
      page: "/sessions",
      sessionId: decodeURIComponent(normalized.slice("/sessions/".length)),
      toolName: null,
    };
  }
  if (
    normalized.startsWith("/metrics/") &&
    normalized.length > "/metrics/".length
  ) {
    return {
      page: "/metrics",
      sessionId: null,
      toolName: decodeURIComponent(normalized.slice("/metrics/".length)),
    };
  }
  return {
    page: VALID_ROUTES.has(normalized as RoutePath)
      ? (normalized as RoutePath)
      : "/dashboard",
    sessionId: null,
    toolName: null,
  };
}

export function useAppLocation(): AppLocation {
  const hash = useSyncExternalStore(subscribe, hashValue, () => "/dashboard");
  return parseLocation(hash);
}

/** `itemId` is a session ID under /sessions and a tool name under /metrics. */
export function routeHref(path: RoutePath, itemId?: string): string {
  return itemId === undefined
    ? `#${path}`
    : `#${path}/${encodeURIComponent(itemId)}`;
}

export function navigate(path: RoutePath, itemId?: string): void {
  globalThis.location.hash = routeHref(path, itemId).slice(1);
}

/**
 * Keeps the current page open when a link or the Back button leads elsewhere,
 * and calls `ask` with the function that goes there. Returns the release.
 */
export function holdPage(ask: (leave: () => void) => void): () => void {
  const held = hashValue();
  const release = () => {
    heldHash = null;
    globalThis.removeEventListener("hashchange", onChange);
  };
  const onChange = () => {
    const wanted = globalThis.location.hash.slice(1);
    if (wanted === held) return;
    globalThis.history.replaceState(null, "", `#${held}`);
    ask(() => {
      release();
      globalThis.location.hash = wanted;
    });
  };
  heldHash = held;
  globalThis.addEventListener("hashchange", onChange);
  return release;
}
