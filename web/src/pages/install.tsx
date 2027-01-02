import type { ComponentChildren } from "preact";
import { useEffect, useState } from "preact/hooks";
import { why, type Api } from "../api/api.ts";
import type { FilesView, InstallStep, InstallView } from "../generated/protocol.ts";
import { STEPS, reached } from "../model/install.ts";
import { Big, Small } from "../parts/button.tsx";
import { CopyButton } from "../parts/copy.tsx";
import { Field, Segments } from "../parts/field.tsx";
import { GitHubMark } from "../parts/github.tsx";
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
      <Rail step={view.step} />
      {again !== undefined && <p class="problem">{again}</p>}
      {view.step === "code" && <Code api={api} next={next} />}
      {view.step === "app" && <App api={api} earlier={view.earlier ?? undefined} next={next} />}
      {view.step === "login" && (
        <Card title="登录，当工厂的主人" hint="第一个登录的人就是主人，能加项目、管机器。">
          <Big
            onClick={() => {
              location.assign("/login");
            }}
          >
            <GitHubMark />用 GitHub 登录
          </Big>
        </Card>
      )}
      {view.step === "digits" && (
        <Card title="绑定验证码" hint="重置工厂时要用它。存进手机的「密码」App。">
          <Bind api={api} bound={false} done={next} />
        </Card>
      )}
      {view.step === "files" && <Storage api={api} next={next} />}
    </main>
  );
}

function Rail({ step }: { readonly step: InstallStep }) {
  return (
    <ol class="rail" aria-label="安装到哪一步">
      {STEPS.map(({ id, name }, index) => {
        const state = reached(id, step);
        return (
          <li key={id} class={state} aria-current={state === "now" ? "step" : undefined}>
            <i>{state === "past" ? "✓" : index + 1}</i>
            <span>{name}</span>
          </li>
        );
      })}
    </ol>
  );
}

interface CardProps {
  readonly title: string;
  readonly hint: string;
  readonly children: ComponentChildren;
}

function Card({ title, hint, children }: CardProps) {
  return (
    <section class="panel">
      <h1>{title}</h1>
      <p class="hint">{hint}</p>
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
    <Card title="填安装码" hint="8 位，在 Server 的日志里。">
      <Field name="安装码" flaw={flaw}>
        <input
          class="six"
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
    </Card>
  );
}

function App({ api, earlier, next }: StepProps & { readonly earlier: string | undefined }) {
  const [fresh, setFresh] = useState(earlier === undefined);
  const [whose, setWhose] = useState<"me" | "org">("me");
  const [owner, setOwner] = useState("");
  const [problem, setProblem] = useState("");
  const reuse = async (): Promise<void> => {
    const answer = await api.reuse();
    if (answer.kind === "ok") next();
    else setProblem(why(answer));
  };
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
    <Card title="接上 GitHub" hint="工厂靠一个 GitHub App 读写仓库。">
      {!fresh && (
        <>
          <Big onClick={() => void reuse()}>
            <GitHubMark />
            用上次的
          </Big>
          <p class="hint">{earlier}</p>
          <Small
            onClick={() => {
              setFresh(true);
            }}
          >
            新建一个
          </Small>
        </>
      )}
      {fresh && (
        <>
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
          {earlier !== undefined && (
            <div class="quiet">
              <button
                type="button"
                onClick={() => {
                  setFresh(false);
                }}
              >
                还是用上次的
              </button>
            </div>
          )}
        </>
      )}
      {problem !== "" && <p class="problem">{problem}</p>}
    </Card>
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
  return (
    <Card title="图片和视频存哪" hint="会话交来的图片、视频和模型放这里。只交代码的可以先不配。">
      {problem !== "" && <p class="problem">{problem}</p>}
      {earlier !== undefined && (
        <Files
          api={api}
          earlier={earlier === "none" ? undefined : earlier}
          later="以后再说"
          done={next}
          skip={() =>
            void api.files({ kind: "later" }).then((answer) => {
              if (answer.kind === "ok") next();
              else setProblem(why(answer));
            })
          }
        />
      )}
    </Card>
  );
}

export function Started({ code, go }: { readonly code: string; readonly go: () => void }) {
  return (
    <main class="install">
      <section class="panel">
        <h1>工厂重置了</h1>
        <p class="hint">以前的数据都还在。下面是新的安装码，第一步要填它。</p>
        <output class="fresh">{code}</output>
        <CopyButton text={code} />
        <Big onClick={go}>从头开始</Big>
      </section>
    </main>
  );
}
