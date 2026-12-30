import { LoginCard } from "../components/LoginCard";
import { RecoverCard } from "../components/RecoverCard";
import { RecoveryKeyCard } from "../components/RecoveryKeyCard";
import { SetupCard } from "../components/SetupCard";
import type { Session } from "./useSession";

/** The card of the current sign-in step. It replaces the whole app. */
export function SignInScreen({ session }: { session: Session }) {
  switch (session.step) {
    case "recoveryKey":
      return <RecoveryKeyCard recoveryKey={session.recoveryKey ?? ""} onContinue={session.confirmRecoveryKey} />;
    case "setup":
      return (
        <SetupCard
          pending={session.pending}
          error={session.setupError}
          hasExistingData={session.hasExistingData}
          openbaoAvailable={session.openbaoAvailable}
          onSubmit={(password, passwordConfirm, setupCode, setupMode) =>
            void session.completeSetup(password, passwordConfirm, setupCode, setupMode)
          }
        />
      );
    case "recover":
      return (
        <RecoverCard
          pending={session.pending}
          error={session.recoverError}
          onSubmit={(key, newPassword) => void session.recover(key, newPassword)}
          onBack={session.closeRecover}
        />
      );
    case "login":
      return (
        <LoginCard
          pending={session.pending}
          error={session.loginError}
          oidcEnabled={session.oidcEnabled}
          oidcProviderName={session.oidcProviderName}
          vaultUnlocked={session.vaultState === "unlocked"}
          kmsMode={session.vaultKeyMode === "openbao_kms"}
          onSubmit={(password, username) => void session.unlock(password, username)}
          onForgot={session.openRecover}
          onRetryOpenBao={() => void session.retryKmsUnlock()}
        />
      );
    case null:
      return null;
  }
}
