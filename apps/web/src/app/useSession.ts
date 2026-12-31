import { useEffect, useRef, useState } from "react";

import {
  loadClient,
  lockVault,
  login,
  logout,
  onSessionLost,
  recoverVault,
  retryOpenBaoUnlock,
  setupVault,
  type AdminOpenBao,
  type LedgerClient,
  type RuntimeMode,
} from "../api";
import { useI18n } from "../i18n";
import { consumeOidcError, oidcErrorKey } from "../oidcError";
import { askBeforeOverwrite } from "../openbaoKey";
import { probeHealth, type HealthStatus, type SessionUser, type VaultKeyMode, type VaultState } from "../runtime";
import { mayEdit } from "../roles";
import { authErrorMessage, MIN_PASSWORD_LENGTH } from "./authErrors";
import { forgetOpenPage } from "./useOpenPage";

/** Survives a page reload until the user confirms that the key is stored. */
const RECOVERY_KEY_ITEM = "kinworth.recoveryKey";

export type Session = ReturnType<typeof useSession>;

export interface Connection {
  client: LedgerClient;
  /** The server answers no ledger request before the next sign-in. */
  signInNeeded: boolean;
}

type AccessState = Pick<HealthStatus, "state" | "authRequired" | "authenticated">;

function needsSignIn(health: AccessState): boolean {
  return health.state !== "unlocked" || (health.authRequired && !health.authenticated);
}

/**
 * The connection to the server: who is signed in, whether the vault is open,
 * and the steps that change either of them.
 */
export function useSession() {
  const { t } = useI18n();
  const clientRef = useRef<LedgerClient | null>(null);
  const [preview, setPreview] = useState(false);
  const [mode, setMode] = useState<RuntimeMode | null>(null);
  const [authRequired, setAuthRequired] = useState(false);
  const [authenticated, setAuthenticated] = useState(true);
  const [oidcEnabled, setOidcEnabled] = useState(false);
  const [oidcProviderName, setOidcProviderName] = useState<string | null>(null);
  const [user, setUser] = useState<SessionUser | null>(null);
  const [vaultState, setVaultState] = useState<VaultState>("unlocked");
  const [vaultKeyMode, setVaultKeyMode] = useState<VaultKeyMode>("local_password");
  const [openbaoAvailable, setOpenbaoAvailable] = useState(false);
  const [hasExistingData, setHasExistingData] = useState(false);
  const [pending, setPending] = useState(false);
  const [loginError, setLoginError] = useState<string | null>(null);
  const [setupError, setSetupError] = useState<string | null>(null);
  const [recoverOpen, setRecoverOpen] = useState(false);
  const [recoverError, setRecoverError] = useState<string | null>(null);
  const [recoveryKey, setRecoveryKey] = useState<string | null>(() => {
    if (typeof window === "undefined") {
      return null;
    }
    return window.sessionStorage.getItem(RECOVERY_KEY_ITEM);
  });
  const [connection, setConnection] = useState(0);

  useEffect(() => {
    const oidcError = consumeOidcError();
    const oidcKey = oidcErrorKey(oidcError);
    if (oidcKey) {
      setLoginError(t(oidcKey));
    }
  }, [t]);

  /** Take over what the server says about itself. Without a server, everything is open. */
  function applyHealth(health: HealthStatus | null) {
    setAuthRequired(health?.authRequired === true);
    setAuthenticated(health ? health.authenticated : true);
    setVaultState(health?.state ?? "unlocked");
    setHasExistingData(health?.hasExistingData === true);
    setOidcEnabled(health?.oidcEnabled === true);
    setOidcProviderName(health?.oidcProviderName ?? null);
    setUser(health?.user ?? null);
    setVaultKeyMode(health?.vaultKeyMode ?? "local_password");
    setOpenbaoAvailable(health?.openbaoAvailable === true);
  }

  /** The next sign-in connects anew. The app drops its pages while the sign-in card shows. */
  function forgetSession() {
    setUser(null);
    clientRef.current = null;
  }

  // A session ends when it expires or the server restarts. Ask for a new
  // sign-in then, because every further request would fail.
  useEffect(
    () =>
      onSessionLost(() => {
        void probeHealth().then((health) => {
          if (!health || !needsSignIn(health)) {
            return;
          }
          applyHealth(health);
          forgetSession();
          setLoginError(t("auth.sessionEnded"));
        });
      }),
    [t],
  );

  /** The current client, or a new one after a sign-in or at page load. */
  function connect(isCancelled: () => boolean): Promise<Connection> {
    const existing = clientRef.current;
    if (existing) {
      return Promise.resolve({
        client: existing,
        signInNeeded: mode === "web" && needsSignIn({ state: vaultState, authRequired, authenticated }),
      });
    }
    return loadClient().then((loaded) => {
      clientRef.current = loaded.client;
      if (!isCancelled()) {
        setPreview(loaded.preview);
        setMode(loaded.mode);
        applyHealth(loaded.health);
      }
      return { client: loaded.client, signInNeeded: loaded.health !== null && needsSignIn(loaded.health) };
    });
  }

  /** Load the book again. `connection` counts these calls. */
  function reconnect() {
    setConnection((value) => value + 1);
  }

  function keepRecoveryKey(key: string) {
    window.sessionStorage.setItem(RECOVERY_KEY_ITEM, key);
    setRecoveryKey(key);
  }

  function confirmRecoveryKey() {
    window.sessionStorage.removeItem(RECOVERY_KEY_ITEM);
    setRecoveryKey(null);
    clientRef.current = null;
    reconnect();
  }

  async function completeSetup(
    password: string,
    passwordConfirm: string,
    setupCode: string,
    setupMode: VaultKeyMode = "local_password",
  ) {
    setPending(true);
    setSetupError(null);
    if (password !== passwordConfirm) {
      setSetupError(t("auth.passwordMismatch"));
      setPending(false);
      return;
    }
    if (password.length < MIN_PASSWORD_LENGTH) {
      setSetupError(t("auth.passwordTooShort"));
      setPending(false);
      return;
    }
    try {
      const result = await askBeforeOverwrite(t, (overwriteKey) =>
        setupVault(password, passwordConfirm, setupCode, setupMode, overwriteKey),
      );
      if (result.recoveryKey) {
        keepRecoveryKey(result.recoveryKey);
      }
      setVaultKeyMode(setupMode);
      setVaultState("unlocked");
      setAuthenticated(true);
      const health = await probeHealth();
      if (health) {
        setUser(health.user);
        setAuthenticated(health.authenticated);
        setVaultKeyMode(health.vaultKeyMode);
        setOpenbaoAvailable(health.openbaoAvailable);
      }
      reconnect();
    } catch (err) {
      setSetupError(authErrorMessage(t, err, "auth.passwordTooShort"));
    } finally {
      setPending(false);
    }
  }

  async function unlock(password: string, username?: string) {
    setPending(true);
    setLoginError(null);
    try {
      const health = await login(password, username);
      clientRef.current = null;
      setAuthenticated(health.authenticated);
      setVaultState(health.state);
      setVaultKeyMode(health.vaultKeyMode);
      setOpenbaoAvailable(health.openbaoAvailable);
      setUser(health.user);
      reconnect();
    } catch (err) {
      setLoginError(authErrorMessage(t, err, "auth.invalid"));
    } finally {
      setPending(false);
    }
  }

  async function recover(recovery: string, newPassword: string) {
    setPending(true);
    setRecoverError(null);
    if (newPassword.length < MIN_PASSWORD_LENGTH) {
      setRecoverError(t("auth.passwordTooShort"));
      setPending(false);
      return;
    }
    try {
      const result = await recoverVault(recovery, newPassword);
      keepRecoveryKey(result.recoveryKey);
      setRecoverOpen(false);
      setVaultState("unlocked");
      setAuthenticated(true);
    } catch (err) {
      setRecoverError(authErrorMessage(t, err, "auth.recoverInvalid"));
    } finally {
      setPending(false);
    }
  }

  function closeRecover() {
    setRecoverOpen(false);
    setRecoverError(null);
  }

  /** Rejects when the server did not end the session. */
  async function signOut() {
    await logout();
    // The sign-in card offers what is set up now, not what was at page load.
    const health = await probeHealth();
    if (health) {
      applyHealth(health);
    }
    setAuthenticated(false);
    forgetOpenPage();
    forgetSession();
  }

  /** Rejects when the server did not lock the ledger. */
  async function lockNow() {
    await lockVault();
    forgetOpenPage();
    setAuthenticated(false);
    setVaultState("locked");
    forgetSession();
  }

  /**
   * The settings changed where the key of the ledger comes from. A household
   * password comes with a new recovery key, which the server shows only once.
   */
  function keySwitched(next: AdminOpenBao) {
    setVaultKeyMode(next.vaultKeyMode);
    if (next.recoveryKey) {
      keepRecoveryKey(next.recoveryKey);
    }
  }

  async function retryKmsUnlock() {
    setPending(true);
    setLoginError(null);
    try {
      applyHealth(await retryOpenBaoUnlock());
    } catch (err) {
      setLoginError(authErrorMessage(t, err, "auth.kmsLockedDescription"));
    } finally {
      setPending(false);
    }
  }

  /** The card that covers the app, or `null` once the ledger may be shown. */
  function signInStep(): "recoveryKey" | "setup" | "recover" | "login" | null {
    if (mode !== "web") {
      return null;
    }
    if (recoveryKey) {
      return "recoveryKey";
    }
    if (vaultState === "needs_setup") {
      return "setup";
    }
    if (recoverOpen) {
      return "recover";
    }
    return vaultState === "locked" || (authRequired && !authenticated) ? "login" : null;
  }

  const canSignOut = mode === "web" && authRequired;
  // Before the server has answered, nobody knows who is signed in.
  const canEdit = mode !== null && mayEdit(user);
  return {
    clientRef,
    connection,
    connect,
    reconnect,
    step: signInStep(),
    preview,
    user,
    isAdmin: user?.role === "admin",
    canEdit,
    canSignOut,
    /** Only a vault with a local password can be locked by hand or get a new password. */
    canLock: canSignOut && canEdit && vaultKeyMode === "local_password",
    vaultState,
    vaultKeyMode,
    keySwitched,
    oidcEnabled,
    oidcProviderName,
    openbaoAvailable,
    hasExistingData,
    pending,
    loginError,
    setupError,
    recoverError,
    recoveryKey,
    confirmRecoveryKey,
    completeSetup,
    unlock,
    recover,
    openRecover: () => setRecoverOpen(true),
    closeRecover,
    signOut,
    lockNow,
    retryKmsUnlock,
  };
}
