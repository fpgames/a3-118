import type { ComponentChildren } from "preact";
import { useEffect, useState } from "preact/hooks";
import { why, type Api } from "../api/api.ts";
import type { HouseView } from "../generated/protocol.ts";
import { moment } from "../model/order.ts";
import { Big, Small } from "../parts/button.tsx";
import { Dialog } from "../parts/dialog.tsx";
import { Field } from "../parts/field.tsx";
import { Bind, Six, isSix } from "./digits.tsx";
import { Files, place } from "./files.tsx";

const WORD = "重置";

interface SettingsProps {
  readonly api: Api;
  readonly started: (code: string) => void;
}

type Asked = "files" | "hosts" | "digits" | "reset";

export function Settings({ api, started }: SettingsProps) {
  const [house, setHouse] = useState<HouseView>();
  const [asked, setAsked] = useState<Asked>();
  const [problem, setProblem] = useState("");
  const look = async (): Promise<void> => {
    const answer = await api.house();
    if (answer.kind === "ok") setHouse(answer.value);
    setProblem(answer.kind === "ok" ? "" : why(answer));
  };
  const close = (): void => {
    setAsked(undefined);
  };
  const done = (): void => {
    close();
    void look();
  };
  useEffect(() => {
    void look();
  }, [api]);
  const change = (what: Asked, name: string, danger = false) => (
    <Small
      danger={danger}
      onClick={() => {
        setAsked(what);
      }}
    >
      {name}
    </Small>
  );
  return (
    <main>
      <div class="head">
        <h1>设置</h1>
        {house && <p>{house.address.replace("https://", "")}</p>}
      </div>
      {problem !== "" && <p class="problem">{problem}</p>}
      {house && (
        <>
          <section class="panel settings">
            <Row name="GitHub App">
              {house.app?.url ? (
                <a href={house.app.url} target="_blank" rel="noreferrer">
                  {house.app.url.split("/").at(-1)}
                </a>
              ) : (
                (house.app?.id ?? "用的是一把固定的钥匙")
              )}
            </Row>
            <Row name="图片和视频" act={change("files", house.files ? "换" : "配上")}>
              {house.files ? place(house.files) : <i>还没配，交不了图片和视频</i>}
            </Row>
            <Row name="信得过的大文件服务" act={change("hosts", "改")}>
              {house.lfs_hosts.length === 0 ? "只用 GitHub 自带的" : house.lfs_hosts.join("、")}
            </Row>
            <Row name="验证码" act={change("digits", house.bound ? "换一个" : "绑定")}>
              {house.bound ? <b class="good">✓ 绑定了</b> : <i>还没绑定，网页上重置不了</i>}
            </Row>
          </section>
          <section class="panel settings">
            <Row name="重置工厂" act={change("reset", "重置", true)}>
              第 {house.round} 轮{house.began_at_ms > 0 && `，${moment(house.began_at_ms, Date.now())}开始`}
            </Row>
          </section>
        </>
      )}
      {asked === "files" && house && (
        <Dialog title="图片和视频存哪" onClose={close}>
          <Files api={api} earlier={undefined} later="不改了" done={done} skip={close} />
        </Dialog>
      )}
      {asked === "hosts" && house && <Hosts api={api} hosts={house.lfs_hosts} done={done} close={close} />}
      {asked === "digits" && house && (
        <Dialog title={house.bound ? "换一个验证码" : "绑定验证码"} onClose={close}>
          <Bind api={api} bound={house.bound} done={done} />
          <Foot close={close} />
        </Dialog>
      )}
      {asked === "reset" && house && <Reset api={api} house={house} started={started} close={close} />}
    </main>
  );
}

interface RowProps {
  readonly name: string;
  readonly act?: ComponentChildren;
  readonly children: ComponentChildren;
}

function Row({ name, act, children }: RowProps) {
  return (
    <div class="setting">
      <h2>{name}</h2>
      <p>{children}</p>
      {act}
    </div>
  );
}

function Foot({ close, children }: { readonly close: () => void; readonly children?: ComponentChildren }) {
  return (
    <div class="dialog-foot">
      <p />
      <Big tone="secondary" onClick={close}>
        不改了
      </Big>
      {children}
    </div>
  );
}

interface HostsProps {
  readonly api: Api;
  readonly hosts: readonly string[];
  readonly done: () => void;
  readonly close: () => void;
}

function Hosts({ api, hosts, done, close }: HostsProps) {
  const [text, setText] = useState(hosts.join("\n"));
  const [flaw, setFlaw] = useState<string>();
  const save = async (): Promise<void> => {
    const answer = await api.trust(text.split(/[\s,，、]+/u).filter((host) => host !== ""));
    if (answer.kind === "ok") done();
    else setFlaw(why(answer));
  };
  return (
    <Dialog title="信得过的大文件服务" onClose={close}>
      <Field name="域名，一行一个" flaw={flaw} hint="拉和推大文件时会把授权带过去，别写不认识的。">
        <textarea
          rows={4}
          aria-label="域名，一行一个"
          placeholder="lfs.example.com"
          value={text}
          onInput={(event) => {
            setText(event.currentTarget.value);
          }}
        />
      </Field>
      <Foot close={close}>
        <Big onClick={() => void save()}>保存</Big>
      </Foot>
    </Dialog>
  );
}

interface ResetProps {
  readonly api: Api;
  readonly house: HouseView;
  readonly started: (code: string) => void;
  readonly close: () => void;
}

function Reset({ api, house, started, close }: ResetProps) {
  const [word, setWord] = useState("");
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [flaw, setFlaw] = useState<string>();
  const ready = word.trim() === WORD && isSix(code) && !busy;
  const reset = async (): Promise<void> => {
    if (!ready) return;
    setBusy(true);
    const answer = await api.reset(word, code);
    setBusy(false);
    if (answer.kind === "ok") started(answer.value.code);
    else setFlaw(why(answer));
  };
  const stuck =
    house.unfinished > 0 ? `还有 ${house.unfinished} 件事没做完，做完或者撤销了再来。` : undefined;
  const blocked = stuck ?? (house.bound ? undefined : "先绑定验证码，再来重置。");
  return (
    <Dialog title="重置工厂" danger onClose={close}>
      <p>回到第一次打开的样子：项目、机器、订单、主人和这些设置都要重新来。</p>
      <p class="hint">数据都留着，在主机上能换回来。GitHub 上的 Issue 和 PR 不动。</p>
      {blocked !== undefined && <p class="problem">{blocked}</p>}
      {blocked === undefined && (
        <>
          <Field name={`输入「${WORD}」`}>
            <input
              type="text"
              autocomplete="off"
              aria-label={`输入「${WORD}」`}
              value={word}
              onInput={(event) => {
                setWord(event.currentTarget.value);
              }}
            />
          </Field>
          <Six
            name="手机上现在的 6 位"
            value={code}
            flaw={flaw}
            change={(value) => {
              setFlaw(undefined);
              setCode(value);
            }}
            enter={() => void reset()}
          />
        </>
      )}
      <div class="dialog-foot">
        <p />
        <Big tone="secondary" onClick={close}>
          不重置
        </Big>
        {blocked === undefined && (
          <Big tone="danger" disabled={!ready} onClick={() => void reset()}>
            重置
          </Big>
        )}
      </div>
    </Dialog>
  );
}
