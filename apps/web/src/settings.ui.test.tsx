import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

import type { AdminSettings, AdminUser } from "./api";
import { Header } from "./components/Header";
import { SettingsPage } from "./components/SettingsPage";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import type { SessionUser } from "./runtime";
import { ThemeProvider } from "./theme";

function render(node: ReturnType<typeof createElement>): string {
  return renderToStaticMarkup(createElement(ThemeProvider, null, createElement(I18nProvider, { initial: "de" }, node)));
}

const admin: SessionUser = {
  id: "user-admin",
  username: "admin",
  displayName: "Administrator",
  role: "admin",
  authMode: "local",
  email: "admin@example.com",
};

const member: SessionUser = {
  id: "user-b",
  username: "person-b",
  displayName: "Member",
  role: "member",
  authMode: "local",
  email: null,
};

const users: AdminUser[] = [
  {
    id: "user-admin",
    username: "admin",
    displayName: "Administrator",
    role: "admin",
    authMode: "local",
    oidcSubject: null,
    oidcEmail: null,
    isActive: true,
    isBreakGlass: true,
  },
  {
    id: "user-person-c",
    username: "person-c",
    displayName: "Member",
    role: "member",
    authMode: "both",
    oidcSubject: "subject-person-c",
    oidcEmail: "person-c@example.com",
    isActive: true,
    isBreakGlass: false,
  },
];

const settings: AdminSettings = {
  oidcEnabled: false,
  oidcProviderName: "SSO",
  refreshIntervalHours: 24,
  snapshotEnabled: true,
  snapshotTime: "22:30",
  snapshotTz: "Europe/Zurich",
  oidcConfigured: false,
  oidcSource: null,
  oidcCallbackUrl: null,
  internalIssuerUrl: null,
  oidcAllowedEmails: [],
  issuerUrl: null,
  clientId: null,
  oidcAdminGroups: [],
  oidcMemberGroups: [],
  oidcViewerGroups: [],
  oidcGroupMapping: false,
};

describe("settings console", () => {
  it("shows the settings navigation and user table for an administrator", () => {
    const html = render(
      createElement(SettingsPage, {
        vaultUnlocked: true,
        initialUsers: users,
        initialSettings: settings,
      }),
    );
    assert.match(html, /Benutzer &amp; Rollen/);
    assert.match(html, /SSO \/ OIDC/);
    assert.match(html, /Sicherheit &amp; Tresor/);
    assert.match(html, /Automatik/);
    assert.match(html, /Administrator/);
    assert.match(html, /@admin/);
    assert.match(html, /Member/);
    assert.match(html, /\+ Benutzer anlegen/);
    assert.match(html, /Notfallzugang/);
  });

  it("shows the settings nav item only for administrators", () => {
    const adminHtml = render(
      createElement(Header, {
        view: "wealth",
        members: [],
        personFilter: null,
        pendingRefresh: false,
        onView: () => undefined,
        onPersonFilter: () => undefined,
        onRefresh: () => undefined,
        onManage: () => undefined,
        user: admin,
      }),
    );
    const memberHtml = render(
      createElement(Header, {
        view: "wealth",
        members: [],
        personFilter: null,
        pendingRefresh: false,
        onView: () => undefined,
        onPersonFilter: () => undefined,
        onRefresh: () => undefined,
        onManage: () => undefined,
        user: member,
      }),
    );
    assert.match(adminHtml, new RegExp(de.view.settings));
    assert.match(adminHtml, /Administrator/);
    assert.doesNotMatch(adminHtml, /admin@example.com/);
    assert.doesNotMatch(memberHtml, new RegExp(de.view.settings));
    assert.match(memberHtml, />Member</);
  });
});
