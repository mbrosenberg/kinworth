import { installTestDom } from "./installTestDom";
import assert from "node:assert/strict";
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";

import { App } from "./App";
import type { LedgerClient } from "./api";
import { I18nProvider } from "./i18n";
import { createPreviewClient } from "./preview";
import { ThemeProvider } from "./theme";
import type { PositionQuery } from "./types";

export interface TestRequest {
  method: string;
  path: string;
  query: URLSearchParams;
  body: any;
}

/** The answer to one request, or `undefined` for the answer of the demo. A `Response` is passed on as it is. */
export type Respond = (request: TestRequest, demo: LedgerClient) => unknown;

export const TEST_USER = {
  id: "user-a",
  username: "person.a",
  displayName: "Person A",
  role: "admin",
  authMode: "local",
  email: null,
};

const realFetch = globalThis.fetch;
let root: Root | null = null;

/** What the server says about itself while somebody is signed in. */
export function health(patch: Record<string, unknown> = {}) {
  return {
    ok: true,
    state: "unlocked",
    authenticated: true,
    hasExistingData: true,
    authRequired: true,
    oidcEnabled: false,
    oidcProviderName: null,
    user: TEST_USER,
    vaultKeyMode: "local_password",
    openbaoAvailable: false,
    ...patch,
  };
}

export function failure(code: string, status = 400): Response {
  return Response.json({ code, detail: "" }, { status });
}

/** What the demo answers to a `GET`. */
export async function demoAnswer(demo: LedgerClient, { path, query }: TestRequest): Promise<unknown> {
  const ownerId = query.has("ownerId") ? Number(query.get("ownerId")) : null;
  switch (path) {
    case "/api/health":
      return health();
    case "/api/portfolio":
      return demo.loadDashboard(null);
    case "/api/cashflow":
      return demo.loadCashflow();
    case "/api/analysis":
      return demo.loadAnalysis("YTD", null);
    case "/api/planning":
      return demo.loadPlanning();
    case "/api/history":
      return demo.listHistory(ownerId);
    case "/api/history/wealth":
      return demo.listWealthHistory(ownerId);
    case "/api/history/status":
      return demo.historyStatus();
    case "/api/history/depots":
      return demo.listDepotHistory({
        range: query.get("range") ?? "1Y",
        category: query.get("category") ?? "all",
        accountKey: query.get("accountKey"),
        ownerId,
      });
    case "/api/positions/detail":
      return demo.getPositionDetail(Object.fromEntries(query) as unknown as PositionQuery);
    case "/api/isin-aliases":
      return [];
    default:
      return undefined;
  }
}

/** Open the whole app against a server that answers with the data of the demo. Returns all requests. */
export async function openApp(respond: Respond = () => undefined, url?: string): Promise<TestRequest[]> {
  const { window } = installTestDom();
  if (url) {
    window.history.replaceState(null, "", url);
  }
  for (const name of ["localStorage", "sessionStorage"] as const) {
    Object.defineProperty(globalThis, name, { value: window[name], configurable: true });
  }
  const demo = createPreviewClient();
  const requests: TestRequest[] = [];
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const { pathname, searchParams } = new URL(String(input), "http://localhost");
    const request: TestRequest = {
      method: init?.method ?? "GET",
      path: pathname,
      query: searchParams,
      body: init?.body ? JSON.parse(String(init.body)) : null,
    };
    requests.push(request);
    const answer = (await respond(request, demo)) ?? (request.method === "GET" ? await demoAnswer(demo, request) : undefined);
    assert.notEqual(answer, undefined, `unexpected request ${request.method} ${request.path}`);
    return answer instanceof Response ? answer : Response.json(answer);
  }) as typeof fetch;
  await mountApp();
  return requests;
}

/** Load the page anew. The storage of the browser stays. */
export async function mountApp() {
  await act(async () => root?.unmount());
  const host = document.createElement("div");
  document.body.replaceChildren(host);
  root = createRoot(host);
  await act(async () => {
    root?.render(createElement(ThemeProvider, null, createElement(I18nProvider, { initial: "de" }, createElement(App))));
  });
  await settle();
}

export async function closeApp() {
  await act(async () => root?.unmount());
  root = null;
  globalThis.fetch = realFetch;
}

export async function settle() {
  for (let round = 0; round < 5; round += 1) {
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 5));
    });
  }
}

export function pageText(): string {
  return document.body.textContent ?? "";
}

export function findButton(label: string): HTMLButtonElement | undefined {
  return [...document.querySelectorAll("button")].find(
    (item) => item.textContent?.includes(label) || item.getAttribute("aria-label") === label,
  );
}

export async function press(label: string) {
  const button = findButton(label);
  assert.ok(button, `no button "${label}"`);
  await act(async () => button.click());
  await settle();
}

export async function fill(field: Element | null | undefined, value: string) {
  assert.ok(field instanceof window.HTMLInputElement || field instanceof window.HTMLSelectElement, "no such field");
  await act(async () => {
    Object.getOwnPropertyDescriptor(Object.getPrototypeOf(field), "value")?.set?.call(field, value);
    field.dispatchEvent(new window.Event(field instanceof window.HTMLSelectElement ? "change" : "input", { bubbles: true }));
  });
}

export async function submit(form: Element | null | undefined) {
  assert.ok(form instanceof window.HTMLFormElement, "no such form");
  await act(async () => form.requestSubmit());
  await settle();
}
