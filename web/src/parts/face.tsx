import { useState } from "preact/hooks";

interface FaceProps {
  readonly login: string;
  readonly large?: boolean;
}

export function Face({ login, large = false }: FaceProps) {
  const [missing, setMissing] = useState("");
  const size = large ? "face large" : "face";
  if (missing === login)
    return (
      <span class={`${size} letter`} aria-hidden="true">
        {login.slice(0, 1).toUpperCase()}
      </span>
    );
  return (
    <img
      class={size}
      src={`/v1/faces/${encodeURIComponent(login)}`}
      alt=""
      onError={() => {
        setMissing(login);
      }}
    />
  );
}
