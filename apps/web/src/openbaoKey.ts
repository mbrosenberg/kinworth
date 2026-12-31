import { readFailure } from "./api";
import type { Translate } from "./i18n";

/** Store the key in OpenBao, and ask before that replaces one that another server may need. */
export async function askBeforeOverwrite<T>(
  t: Translate,
  store: (overwriteKey: boolean) => Promise<T>,
): Promise<T> {
  try {
    return await store(false);
  } catch (err) {
    if (readFailure(err).code !== "openbao_key_exists" || !window.confirm(t("settings.openbaoConfirmOverwrite"))) {
      throw err;
    }
    return store(true);
  }
}
