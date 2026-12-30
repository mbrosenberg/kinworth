import { readFailure } from "../api";
import { isErrorCode, type MessageKey, type Translate } from "../i18n";

export const MIN_PASSWORD_LENGTH = 10;

export function authErrorMessage(t: Translate, err: unknown, fallback: MessageKey): string {
  const failure = readFailure(err);
  if (failure.code === "too_many_attempts") {
    return t("auth.rateLimited");
  }
  if (isErrorCode(failure.code)) {
    return t(`errors.${failure.code}`);
  }
  return t(fallback);
}
