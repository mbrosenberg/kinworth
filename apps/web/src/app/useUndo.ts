import { useRef, useState } from "react";

import type { Reload } from "../appReload";
import { restoreUndo, type UndoOffer } from "../undo";
import type { Notice, Notices } from "./useNotice";
import type { Session } from "./useSession";

/** The offer to take back the last change. A newer change replaces it. */
export function useUndo(
  session: Session,
  notices: Notices,
  reload: Reload,
  showChange: (refresh: Reload, confirmation: Notice) => Promise<void>,
) {
  const [current, setCurrent] = useState<(UndoOffer & { id: number }) | null>(null);
  const [pending, setPending] = useState(false);
  const [failed, setFailed] = useState(false);
  const seq = useRef(0);

  function offer(next: UndoOffer) {
    seq.current += 1;
    setFailed(false);
    setPending(false);
    setCurrent({ ...next, id: seq.current });
  }

  async function undo() {
    const client = session.clientRef.current;
    if (!client || !current) {
      return;
    }
    setPending(true);
    setFailed(false);
    try {
      await restoreUndo(client, current.action);
      setCurrent(null);
      await showChange(reload, { kind: "undone" });
    } catch (err) {
      setFailed(true);
      notices.showFailure(err);
      try {
        await reload();
      } catch {
        // Keep the last loaded dashboard if the follow-up reload also fails.
      }
    } finally {
      setPending(false);
    }
  }

  function dismiss() {
    setCurrent(null);
    setFailed(false);
  }

  return { current, pending, failed, offer, undo, dismiss };
}
