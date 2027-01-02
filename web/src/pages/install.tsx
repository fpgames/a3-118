import type { ComponentChildren } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import { why, type Api } from "../api/api.ts";
import type { FilesView, InstallView } from "../generated/protocol.ts";
import { INSTALL } from "../model/steps.ts";
import { Big, Small } from "../parts/button.tsx";
import { Copy, CopyButton } from "../parts/copy.tsx";
import { Field, Segments } from "../parts/field.tsx";
import { GitHubMark } from "../parts/github.tsx";
import { Rail } from "../parts/rail.tsx";
import { Bind } from "./digits.tsx";
import { Files } from "./files.tsx";

const AGAIN: Readonly<Record<string, string>> = {
  install: "GitHub App 没建成，再试一次。",
  login: "刚才没有登录成，再试一次。",
};

interface InstallProps {
  readonly api: Api;
  readonly view: InstallView;
  readonly refresh: () => Promise<void>;
}

export function Install({ api, view, refresh }: InstallProps) {
  const [changing, setChanging] = useState(false);
  const query = new URLSearchParams(location.search);
  const again = [...query.keys()].map((name) => AGAIN[name]).find((text) => text !== undefined);
  const next = (): void => {
    history.replaceState(null, "", "/");
    void refresh();
  };
  return (
    <main class="install">
      <header>
        <img src="/icon.png" alt="" />
        <span class="logo">
          A3<i>-</i>118
        </span>
      </header>
      <Rail
        label="安装到哪一步"
        steps={INSTALL}
        now={view.step === "login" && changing ? "app" : view.step}
      />
      {again !== undefined && <p class="problem">{again}</p>}
      {view.step === "code" && <Code api={api} next={next} />}
      {view.step === "app" && <App api={api} earlier={view.earlier ?? undefined} next={next} />}
      {view.step === "login" && (
        <Login api={api} view={view} next={next} changing={changing} change={setChanging} />
      )}
      {view.step === "digits" && (
        <Card
          title="绑定验证码"
          hint="以后重置工厂要用它。iPhone 存进「密码」，安卓用 Google Authenticator 这类 App。"
        >
          <Bind
            api={api}
            bound={false}
            done={next}
            frame={({ body, act }) => (
              <div class="bind">
                {body}
                {act}
              </div>
            )}
          />
        </Card>
      )}
      {view.step === "files" && <Storage api={api} next={next} />}
    </main>
  );
}

interface CardProps {
  readonly title: string;
  readonly hint?: string;
  readonly children: ComponentChildren;
}

function Card({ title, hint, children }: CardProps) {
  return (
    <section class="panel">
      <h1>{title}</h1>
      {hint !== undefined && <p class="hint">{hint}</p>}
      {children}
    </section>
  );
}

interface StepProps {
  readonly api: Api;
  readonly next: () => void;
}

function Code({ api, next }: StepProps) {
  const [code, setCode] = useState("");
  const [flaw, setFlaw] = useState<string>();
  const enter = async (): Promise<void> => {
    const answer = await api.enter(code);
    if (answer.kind === "ok") next();
    else setFlaw(why(answer));
  };
  return (
    <Card title="填安装码" hint="8 位，只有管着这台主机的人看得到。">
      <Field name="安装码" flaw={flaw}>
        <input
          class="code"
          type="text"
          autocomplete="off"
          autocapitalize="characters"
          spellcheck={false}
          aria-label="安装码"
          placeholder="XXXX-XXXX"
          value={code}
          onInput={(event) => {
            setFlaw(undefined);
            setCode(event.currentTarget.value.toUpperCase());
          }}
          onKeyDown={(event) => {
            if (event.key === "Enter") void enter();
          }}
        />
      </Field>
      <Big disabled={code.trim() === ""} onClick={() => void enter()}>
        继续
      </Big>
      <details>
        <summary>在哪看</summary>
        <p class="hint">在主机上放 compose.yaml 的目录里运行这一句，最后一个就是。</p>
        <Copy label="命令" text="docker compose logs server | grep 安装码" />
      </details>
    </Card>
  );
}

interface LoginProps extends StepProps {
  readonly view: InstallView;
  readonly changing: boolean;
  readonly change: (changing: boolean) => void;
}

function Login({ api, view, next, changing, change }: LoginProps) {
  const [problem, setProblem] = useState("");
  const { person, app, earlier } = view;
  const take = async (): Promise<void> => {
    const answer = await api.crown();
    if (answer.kind === "ok") next();
    else setProblem(why(answer));
  };
  if (changing)
    return (
      <App
        api={api}
        earlier={earlier ?? undefined}
        next={() => {
          change(false);
          next();
        }}
        back={() => {
          change(false);
        }}
      />
    );
  if (person)
    return (
      <Card title="用这个账号当主人？" hint="定了以后要重置工厂才能换。">
        <b class="account">
          <GitHubMark />
          {person}
        </b>
        <Big onClick={() => void take()}>就用它</Big>
        <Small
          onClick={() => {
            location.assign("/login?pick=1");
          }}
        >
          换一个账号
        </Small>
        {problem !== "" && <p class="problem">{problem}</p>}
      </Card>
    );
  return (
    <Card title="登录，当工厂的主人">
      <Big
        onClick={() => {
          location.assign("/login");
        }}
      >
        <GitHubMark />用 GitHub 登录
      </Big>
      <p class="hint">接的是 {app}</p>
      <div class="quiet">
        <button
          type="button"
          onClick={() => {
            change(true);
          }}
        >
          换一个 GitHub App
        </button>
      </div>
    </Card>
  );
}

interface AppProps extends StepProps {
  readonly earlier: string | undefined;
  readonly back?: () => void;
}

const WAYS = [
  { id: "have", name: "用已经有的" },
  { id: "make", name: "新建一个" },
] as const;

function App({ api, earlier, next, back }: AppProps) {
  const [way, setWay] = useState<"have" | "make">(earlier === undefined && !back ? "make" : "have");
  return (
    <Card title="接上 GitHub">
      <Segments label="用哪个 GitHub App" options={WAYS} chosen={way} choose={setWay} />
      {way === "have" ? <Have api={api} earlier={earlier} next={next} /> : <Make api={api} />}
      {back && (
        <div class="quiet">
          <button type="button" onClick={back}>
            不换了
          </button>
        </div>
      )}
    </Card>
  );
}

function Have({ api, earlier, next }: StepProps & { readonly earlier: string | undefined }) {
  const [filling, setFilling] = useState(earlier === undefined);
  const [id, setId] = useState("");
  const [secret, setSecret] = useState("");
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const file = useRef<HTMLInputElement>(null);
  const send = async (asking: ReturnType<Api["reuse"]>): Promise<void> => {
    setBusy(true);
    setProblem("");
    const answer = await asking;
    setBusy(false);
    if (answer.kind === "ok") next();
    else setProblem(why(answer));
  };
  const swap = (name: string, to: boolean) => (
    <div class="quiet">
      <button
        type="button"
        disabled={busy}
        onClick={() => {
          setProblem("");
          setFilling(to);
        }}
      >
        {name}
      </button>
    </div>
  );
  const fault = problem !== "" && <p class="problem">{problem}</p>;
  if (!filling)
    return (
      <div class="bind">
        <Big disabled={busy} onClick={() => void send(api.reuse())}>
          <GitHubMark />
          {busy ? "正在核对…" : `用 ${earlier}`}
        </Big>
        {fault}
        {swap("填另一个", true)}
      </div>
    );
  return (
    <div class="bind">
      <p class="hint">这三样在 GitHub 上那个 App 的设置页里。</p>
      <Field name="Client ID">
        <input
          type="text"
          autocomplete="off"
          aria-label="Client ID"
          placeholder="Iv23li…"
          value={id}
          onInput={(event) => {
            setId(event.currentTarget.value.trim());
          }}
        />
      </Field>
      <Field name="Client secret">
        <input
          type="password"
          autocomplete="off"
          aria-label="Client secret"
          value={secret}
          onInput={(event) => {
            setSecret(event.currentTarget.value.trim());
          }}
        />
      </Field>
      <Field name="私钥">
        <textarea
          rows={3}
          spellcheck={false}
          aria-label="私钥"
          placeholder="从头到尾整段粘进来"
          value={key}
          onInput={(event) => {
            setKey(event.currentTarget.value);
          }}
        />
        <input
          ref={file}
          type="file"
          hidden
          aria-label="私钥文件"
          onChange={(event) => void event.currentTarget.files?.[0]?.text().then(setKey)}
        />
      </Field>
      <Small onClick={() => file.current?.click()}>选下载好的 .pem 文件</Small>
      <Copy label="回调地址" text={`${location.origin}/login/callback`} />
      <p class="hint">那个 App 的 Callback URL 里要有上面这一条。</p>
      <Big
        disabled={busy || id === "" || secret === "" || key.trim() === ""}
        onClick={() =>
          void send(api.adopt({ address: location.origin, client_id: id, client_secret: secret, key }))
        }
      >
        {busy ? "正在核对…" : "接上"}
      </Big>
      {fault}
      {earlier !== undefined && swap(`还是用 ${earlier}`, false)}
    </div>
  );
}

function Make({ api }: { readonly api: Api }) {
  const [whose, setWhose] = useState<"me" | "org">("me");
  const [owner, setOwner] = useState("");
  const [problem, setProblem] = useState("");
  const make = async (): Promise<void> => {
    const answer = await api.draft({ address: location.origin, ...(whose === "org" ? { owner } : {}) });
    if (answer.kind !== "ok") {
      setProblem(why(answer));
      return;
    }
    const form = document.createElement("form");
    form.method = "post";
    form.action = answer.value.url;
    const field = document.createElement("input");
    field.type = "hidden";
    field.name = "manifest";
    field.value = answer.value.manifest;
    form.append(field);
    document.body.append(form);
    form.submit();
  };
  return (
    <div class="bind">
      <Field name="放在谁名下">
        <Segments
          label="放在谁名下"
          options={[
            { id: "me", name: "我自己" },
            { id: "org", name: "一个组织" },
          ]}
          chosen={whose}
          choose={setWhose}
        />
      </Field>
      {whose === "org" && (
        <Field name="组织的名字">
          <input
            type="text"
            aria-label="组织的名字"
            placeholder="my-org"
            value={owner}
            onInput={(event) => {
              setOwner(event.currentTarget.value.trim());
            }}
          />
        </Field>
      )}
      <Big disabled={whose === "org" && owner === ""} onClick={() => void make()}>
        <GitHubMark />去 GitHub 新建
      </Big>
      <p class="hint">权限都填好了，在 GitHub 上点一下绿色的按钮就回来。</p>
      {problem !== "" && <p class="problem">{problem}</p>}
    </div>
  );
}

function Storage({ api, next }: StepProps) {
  const [earlier, setEarlier] = useState<FilesView | "none">();
  const [problem, setProblem] = useState("");
  useEffect(() => {
    void api.house().then((answer) => {
      if (answer.kind === "ok") setEarlier(answer.value.earlier ?? "none");
      else setProblem(why(answer));
    });
  }, [api]);
  const skip = async (): Promise<void> => {
    const answer = await api.files({ kind: "later" });
    if (answer.kind === "ok") next();
    else setProblem(why(answer));
  };
  return (
    <Card title="图片和视频存哪" hint="只交代码的可以先不配。">
      {problem !== "" && <p class="problem">{problem}</p>}
      {earlier !== undefined && (
        <Files
          api={api}
          earlier={earlier === "none" ? undefined : earlier}
          done={next}
          frame={({ body, act, aside, busy }) => (
            <div class="bind">
              {body}
              {act}
              <div class="quiet">
                {aside}
                <button type="button" disabled={busy} onClick={() => void skip()}>
                  以后再说
                </button>
              </div>
            </div>
          )}
        />
      )}
    </Card>
  );
}

const TRIES = 20;
const PAUSE_MS = 500;

export function Started({ api, code }: { readonly api: Api; readonly code: string }) {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const go = async (): Promise<void> => {
    setBusy(true);
    setProblem("");
    for (let count = 0; count < TRIES; count += 1) {
      const answer = await api.enter(code);
      if (answer.kind === "ok") {
        location.assign("/");
        return;
      }
      await new Promise((done) => setTimeout(done, PAUSE_MS));
    }
    setBusy(false);
    setProblem("工厂还没重新打开，过一会儿再点一次。");
  };
  return (
    <main class="install">
      <section class="panel">
        <h1>工厂重置了</h1>
        <p class="hint">以前的数据都还在。</p>
        <Big disabled={busy} onClick={() => void go()}>
          {busy ? "正在打开…" : "从头开始"}
        </Big>
        {problem !== "" && <p class="problem">{problem}</p>}
        <details>
          <summary>换一台设备接着装</summary>
          <p class="hint">在那台设备上打开工厂，第一步填这个安装码。</p>
          <output class="fresh">{code}</output>
          <CopyButton text={code} />
        </details>
      </section>
    </main>
  );
}
