import { useEffect, useState } from "preact/hooks";
import type { Answer, Api } from "../api/api.ts";
import type { KnockView } from "../generated/protocol.ts";

const LOOK_AGAIN_MS = 3_000;

export interface Knocks {
  readonly waiting: readonly KnockView[] | undefined;
  readonly drop: (number: string) => void;
  readonly again: () => Promise<Answer<KnockView[]>>;
}

export function useKnocks(api: Api, wanted: boolean): Knocks {
  const [waiting, setWaiting] = useState<readonly KnockView[]>();
  useEffect(() => {
    if (!wanted) return undefined;
    let gone = false;
    const look = async (): Promise<void> => {
      const answer = await api.knocks();
      if (!gone && answer.kind === "ok") setWaiting(answer.value);
    };
    void look();
    const timer = setInterval(() => void look(), LOOK_AGAIN_MS);
    return () => {
      gone = true;
      clearInterval(timer);
    };
  }, [api, wanted]);
  return {
    waiting,
    drop: (number) => {
      setWaiting((all) => all?.filter((one) => one.number !== number));
    },
    again: async () => {
      const answer = await api.listenAgain();
      if (answer.kind === "ok") setWaiting(answer.value);
      return answer;
    },
  };
}
