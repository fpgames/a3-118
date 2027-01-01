import type { CiView } from "../generated/protocol.ts";
import { LIGHTS } from "../model/order.ts";
import { Light } from "../parts/light.tsx";

const SHOWN = 8;

interface ChecksProps {
  readonly ci: CiView;
  readonly page: string;
}

export function Checks({ ci: { runs, problem }, page }: ChecksProps) {
  const more = runs.length - SHOWN;
  return (
    <nav class="lights" aria-label="GitHub 自动检查">
      {runs.slice(0, SHOWN).map(({ name, state, url }) => (
        <a
          key={`${name} ${url ?? ""}`}
          href={url ?? page}
          target="_blank"
          rel="noreferrer"
          aria-label={`${name}，${LIGHTS[state]}`}
        >
          <Light kind={state} />
          <span>{name}</span>
        </a>
      ))}
      {more > 0 && (
        <a href={page} target="_blank" rel="noreferrer" aria-label={`还有 ${more} 项检查`}>
          +{more}
        </a>
      )}
      {typeof problem === "string" && (
        <a href={page} target="_blank" rel="noreferrer">
          <Light kind="unknown" />
          <span>{problem}</span>
        </a>
      )}
    </nav>
  );
}
