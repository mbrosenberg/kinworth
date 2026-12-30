import { useState } from "react";

import { changePassword } from "../api";
import { useI18n } from "../i18n";
import { authErrorMessage, MIN_PASSWORD_LENGTH } from "./authErrors";

/** The card that changes the vault password. */
export function usePasswordChange() {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState(false);

  async function submit(currentPassword: string, newPassword: string) {
    setPending(true);
    setError(null);
    if (newPassword.length < MIN_PASSWORD_LENGTH) {
      setError(t("auth.passwordTooShort"));
      setPending(false);
      return;
    }
    try {
      await changePassword(currentPassword, newPassword);
      setOpen(false);
    } catch (err) {
      setError(authErrorMessage(t, err, "auth.invalid"));
    } finally {
      setPending(false);
    }
  }

  function cancel() {
    setOpen(false);
    setError(null);
  }

  return { open, error, pending, show: () => setOpen(true), submit, cancel };
}
