import { useEffect, useRef } from "preact/hooks";
import type { AdviceView, ConcernView } from "../generated/protocol.ts";
import { useHere } from "../parts/here.ts";
import { Sign } from "../parts/sign.tsx";

const SAYS = { same: "像同一件事", wait: "要等它先做完", touch: "要改同一块" } as const;

interface ConcernProps {
  readonly concern: ConcernView;
  readonly change: (pipeline: string) => void;
}

function Concern({ concern, change }: ConcernProps) {
  const here = useHere();
  switch (concern.kind) {
    case "same":
    case "wait":
    case "touch":
      return (
        <li>
          <Sign kind={concern.kind} />
          <a href={here(`/o/${concern.order}`)} target="_blank" rel="noreferrer">
            <b>
              {SAYS[concern.kind]} #{concern.order}
            </b>
            <span>{concern.title}</span>
          </a>
          <em>{concern.sure}%</em>
        </li>
      );
    case "unclear":
      return (
        <li>
          <Sign kind="unclear" />
          <b>没写清楚</b>
        </li>
      );
    case "pipeline":
      return (
        <li>
          <Sign kind="pipeline" />
          <b>更像「{concern.name}」</b>
          <button
            type="button"
            class="small"
            onClick={() => {
              change(concern.pipeline);
            }}
          >
            换成它
          </button>
        </li>
      );
  }
}

interface AdviceProps {
  readonly advice: AdviceView;
  readonly change: (pipeline: string) => void;
}

export function Advice({ advice: { concerns, problem }, change }: AdviceProps) {
  const ref = useRef<HTMLUListElement>(null);
  useEffect(() => {
    ref.current?.scrollIntoView({ block: "center" });
  }, []);
  return (
    <ul ref={ref} class="advice" role="status">
      {concerns.map((concern) => (
        <Concern
          key={`${concern.kind} ${"order" in concern ? concern.order : ""}`}
          concern={concern}
          change={change}
        />
      ))}
      {typeof problem === "string" && (
        <li>
          <Sign kind="unclear" />
          <p>
            <b>没查成</b>
            <span>{problem}</span>
          </p>
        </li>
      )}
    </ul>
  );
}
