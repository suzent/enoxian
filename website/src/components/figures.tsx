/**
 * Diagrams for the explainer pages (website/content/). Drawn as inline SVG in
 * the landing page's language: paper ground, ink strokes, construction
 * circles, mono labels, dot dither. Colours come from the --enox-* tokens, so
 * they follow the light/dark theme. Packets animate with SMIL and are hidden
 * under prefers-reduced-motion (see .fig-packet in global.css).
 *
 * In Markdown, a line `:::figure <name>` places one of these.
 */
import type { ReactNode } from "react";
import type { Locale } from "@/lib/locales";
import { AgentMark } from "./landing/AgentMark";

type Copy = Record<string, string>;
type Bilingual = { en: Copy; "zh-Hans": Copy };

/* ---------- shared pieces ---------- */

function Defs({ id }: { id: string }) {
  return (
    <defs>
      <pattern id={`${id}-dots`} width="5" height="5" patternUnits="userSpaceOnUse">
        <circle cx="1.2" cy="1.2" r="0.75" className="fig-solid" opacity="0.28" />
      </pattern>
      <pattern
        id={`${id}-hatch`}
        width="6"
        height="6"
        patternUnits="userSpaceOnUse"
        patternTransform="rotate(45)"
      >
        <line x1="0" y1="0" x2="0" y2="6" className="fig-ink" strokeWidth="0.8" opacity="0.45" />
      </pattern>
      <marker
        id={`${id}-arrow`}
        viewBox="0 0 8 8"
        refX="7"
        refY="4"
        markerWidth="7"
        markerHeight="7"
        orient="auto-start-reverse"
      >
        <path d="M0 0 L8 4 L0 8 z" className="fig-solid" />
      </marker>
    </defs>
  );
}

function Packet({
  path,
  dur,
  begin = "0s",
  r = 2.6,
}: {
  path: string;
  dur: string;
  begin?: string;
  r?: number;
}) {
  return (
    <circle r={r} className="fig-solid fig-packet" opacity="0">
      <animateMotion path={path} dur={dur} begin={begin} repeatCount="indefinite" />
      <animate
        attributeName="opacity"
        values="0;1;1;0"
        keyTimes="0;0.12;0.85;1"
        dur={dur}
        begin={begin}
        repeatCount="indefinite"
      />
    </circle>
  );
}

function FolderGlyph({ x, y, s = 1 }: { x: number; y: number; s?: number }) {
  return (
    <path
      transform={`translate(${x} ${y}) scale(${s})`}
      d="M0 2 h5 l1.5 2 h7.5 v8 h-14 z"
      className="fig-ink"
      strokeWidth={1.1 / s}
      strokeLinejoin="round"
    />
  );
}

/** A device card centred on (x, y). */
function Device({
  x,
  y,
  name,
  sub,
  w = 108,
  h = 36,
  emphasis = false,
}: {
  x: number;
  y: number;
  name: string;
  sub?: string;
  w?: number;
  h?: number;
  emphasis?: boolean;
}) {
  return (
    <g>
      <rect
        x={x - w / 2}
        y={y - h / 2}
        width={w}
        height={h}
        rx="3"
        className="fig-paper fig-ink"
        strokeWidth={emphasis ? 1.8 : 1.1}
      />
      <FolderGlyph x={x - w / 2 + 9} y={y - 7} />
      <text x={x - w / 2 + 29} y={sub ? y - 2 : y + 4} className="fig-label fig-strong">
        {name}
      </text>
      {sub && (
        <text x={x - w / 2 + 29} y={y + 10} className="fig-small fig-muted">
          {sub}
        </text>
      )}
    </g>
  );
}

function AgentChip({ x, y, handle }: { x: number; y: number; handle: string }) {
  const w = 30 + (handle.length + 1) * 5.8;
  return (
    <g>
      <rect x={x - w / 2} y={y - 9} width={w} height="18" rx="9" className="fig-paper fig-ink" strokeWidth="0.9" />
      <g transform={`translate(${x - w / 2 + 6} ${y - 5.5})`} className="fig-mark">
        <AgentMark handle={handle} size={11} />
      </g>
      <text x={x - w / 2 + 20} y={y + 3.5} className="fig-small fig-strong">
        @{handle}
      </text>
    </g>
  );
}

function Frame({
  id,
  label,
  caption,
  title,
  viewBox,
  children,
}: {
  id: string;
  label: string;
  caption: string;
  title: string;
  viewBox: string;
  children: ReactNode;
}) {
  return (
    <figure className="fig not-prose">
      <div className="fig-head">
        <span>{label}</span>
        <span aria-hidden="true">enoxian</span>
      </div>
      <div className="fig-canvas">
        <svg viewBox={viewBox} role="img" aria-labelledby={`${id}-title`}>
          <title id={`${id}-title`}>{title}</title>
          <Defs id={id} />
          {children}
        </svg>
      </div>
      <figcaption>{caption}</figcaption>
    </figure>
  );
}

/* ---------- 1 · cloud vs. circle ---------- */

const topologyCopy: Bilingual = {
  en: {
    label: "Fig. 1 · Topology",
    cloud: "Cloud workspace",
    circle: "Enoxian Circle",
    server: "Provider server",
    cloudNote: "every edit passes through one server",
    circleNote: "every device holds the full folder",
    noServer: "no server",
    title:
      "Left: four devices syncing through one provider server. Right: five devices in an Enoxian Circle, each linked directly to every other with no server.",
    caption:
      "A cloud workspace routes every change through the provider. A Circle syncs device to device, and each device keeps the whole shared folder.",
  },
  "zh-Hans": {
    label: "图 1 · 拓扑",
    cloud: "云端协作空间",
    circle: "Enoxian Circle",
    server: "服务商服务器",
    cloudNote: "每次修改都要经过同一台服务器",
    circleNote: "每台设备都持有完整文件夹",
    noServer: "无服务器",
    title:
      "左：四台设备通过一台服务商服务器同步。右：Enoxian Circle 中的五台设备两两直连，没有服务器。",
    caption: "云端协作空间让每次修改都经过服务商；Circle 在设备之间直接同步，每台设备都保存完整的共享文件夹。",
  },
};

function TopologyFigure({ locale }: { locale: Locale }) {
  const t = topologyCopy[locale];
  const id = "fig-topology";
  const cloudDevices = [
    { x: 70, y: 92, name: "laptop" },
    { x: 270, y: 92, name: "desktop" },
    { x: 70, y: 248, name: "phone" },
    { x: 270, y: 248, name: "tablet" },
  ];
  const cx = 545;
  const cy = 172;
  const R = 114;
  const ring = ["MacBook", "Home Mini", "Studio PC", "ThinkPad", "Lab Server"].map((name, i) => {
    const a = ((-90 + i * 72) * Math.PI) / 180;
    return { name, x: cx + R * Math.cos(a), y: cy + R * Math.sin(a) };
  });
  const pairs: [number, number][] = [];
  for (let i = 0; i < ring.length; i++)
    for (let j = i + 1; j < ring.length; j++) pairs.push([i, j]);

  return (
    <Frame id={id} label={t.label} caption={t.caption} title={t.title} viewBox="0 0 720 320">
      {/* left: hub and spoke */}
      <text x="20" y="30" className="fig-label fig-caps">{t.cloud}</text>
      {cloudDevices.map((d, i) => (
        <g key={d.name}>
          <line x1={d.x} y1={d.y} x2="170" y2="170" className="fig-ink" strokeWidth="1" />
          <Packet path={`M${d.x} ${d.y} L170 170`} dur="2.4s" begin={`${i * 0.6}s`} />
        </g>
      ))}
      <rect x="118" y="146" width="104" height="48" rx="3" className="fig-paper fig-ink" strokeWidth="1.4" />
      <rect x="118" y="146" width="104" height="48" rx="3" fill={`url(#${id}-hatch)`} />
      <rect x="128" y="162" width="84" height="16" className="fig-paper" />
      <text x="170" y="174" textAnchor="middle" className="fig-small fig-strong">{t.server}</text>
      {cloudDevices.map((d) => (
        <Device key={d.name} x={d.x} y={d.y} name={d.name} w={92} h={30} />
      ))}
      <text x="170" y="298" textAnchor="middle" className="fig-small fig-muted">{t.cloudNote}</text>

      <line x1="360" y1="20" x2="360" y2="300" className="fig-faint" strokeDasharray="2 4" />

      {/* right: full mesh */}
      <text x="380" y="30" className="fig-label fig-caps">{t.circle}</text>
      <circle cx={cx} cy={cy} r={R + 30} className="fig-faint" strokeDasharray="1 4" fill="none" />
      <circle cx={cx} cy={cy} r={R} className="fig-faint" fill="none" />
      <circle cx={cx} cy={cy} r={R - 58} fill={`url(#${id}-dots)`} />
      {pairs.map(([a, b]) => (
        <line
          key={`${a}-${b}`}
          x1={ring[a].x}
          y1={ring[a].y}
          x2={ring[b].x}
          y2={ring[b].y}
          className="fig-ink"
          strokeWidth="0.9"
        />
      ))}
      {pairs.slice(0, 6).map(([a, b], i) => (
        <Packet
          key={`p${a}-${b}`}
          path={`M${ring[a].x} ${ring[a].y} L${ring[b].x} ${ring[b].y}`}
          dur="2.8s"
          begin={`${i * 0.45}s`}
        />
      ))}
      <rect x={cx - 30} y={cy - 9} width="60" height="18" className="fig-paper" />
      <text x={cx} y={cy + 4} textAnchor="middle" className="fig-small fig-muted">{t.noServer}</text>
      {ring.map((d) => (
        <Device key={d.name} x={d.x} y={d.y} name={d.name} w={100} h={28} />
      ))}
      <text x={cx} y="308" textAnchor="middle" className="fig-small fig-muted">{t.circleNote}</text>
    </Frame>
  );
}

/* ---------- 2 · offline, reconnect, in sync ---------- */

const offlineCopy: Bilingual = {
  en: {
    label: "Fig. 2 · Offline first",
    s1: "01 · Offline",
    s2: "02 · Reconnect",
    s3: "03 · In sync",
    n1: "edits stay on local disk",
    n2: "changes flow peer to peer",
    n3: "both copies complete",
    a: "laptop",
    b: "studio-pc",
    title:
      "Three stages: a laptop edits files while offline, reconnects and exchanges changes directly with a studio PC, and both end with the same complete folder.",
    caption:
      "Offline is the normal case. Edits wait on your own disk and sync directly with the other devices when you reconnect.",
  },
  "zh-Hans": {
    label: "图 2 · 离线优先",
    s1: "01 · 离线",
    s2: "02 · 重新连接",
    s3: "03 · 已同步",
    n1: "修改保存在本地磁盘",
    n2: "变更点对点传输",
    n3: "两份副本都完整",
    a: "laptop",
    b: "studio-pc",
    title: "三个阶段：笔记本离线编辑文件；重新连接后与工作站直接交换变更；最终两台设备拥有相同的完整文件夹。",
    caption: "离线是常态。修改先保存在你自己的磁盘上，重新联网后直接与其他设备同步。",
  },
};

function FileStack({ x, y, n, fresh = 0 }: { x: number; y: number; n: number; fresh?: number }) {
  return (
    <g>
      {Array.from({ length: n }, (_, i) => (
        <rect
          key={i}
          x={x}
          y={y + i * 7}
          width="34"
          height="4"
          rx="1"
          className={i >= n - fresh ? "fig-solid" : "fig-faint-fill"}
        />
      ))}
    </g>
  );
}

function OfflineFigure({ locale }: { locale: Locale }) {
  const t = offlineCopy[locale];
  const id = "fig-offline";
  const stages = [
    { cx: 120, head: t.s1, note: t.n1, state: "offline" },
    { cx: 360, head: t.s2, note: t.n2, state: "sync" },
    { cx: 600, head: t.s3, note: t.n3, state: "done" },
  ] as const;
  return (
    <Frame id={id} label={t.label} caption={t.caption} title={t.title} viewBox="0 0 720 210">
      {stages.map((s, i) => {
        const ax = s.cx - 70;
        const bx = s.cx + 70;
        const y = 92;
        return (
          <g key={s.head}>
            {i > 0 && <line x1={s.cx - 120} y1="18" x2={s.cx - 120} y2="190" className="fig-faint" strokeDasharray="2 4" />}
            <text x={s.cx} y="30" textAnchor="middle" className="fig-label fig-caps">{s.head}</text>
            {s.state === "offline" ? (
              <>
                <line x1={ax + 32} y1={y} x2={s.cx - 10} y2={y} className="fig-ink" strokeDasharray="3 3" />
                <line x1={s.cx + 10} y1={y} x2={bx - 32} y2={y} className="fig-ink" strokeDasharray="3 3" />
                <path d={`M${s.cx - 5} ${y - 5} l10 10 M${s.cx + 5} ${y - 5} l-10 10`} className="fig-ink" strokeWidth="1.4" />
              </>
            ) : (
              <line x1={ax + 32} y1={y} x2={bx - 32} y2={y} className="fig-ink" strokeWidth="1.2" />
            )}
            {s.state === "sync" && (
              <>
                <Packet path={`M${ax + 32} ${y} L${bx - 32} ${y}`} dur="1.6s" />
                <Packet path={`M${ax + 32} ${y} L${bx - 32} ${y}`} dur="1.6s" begin="0.5s" />
                <Packet path={`M${bx - 32} ${y} L${ax + 32} ${y}`} dur="1.6s" begin="1s" />
              </>
            )}
            {[ax, bx].map((x, k) => (
              <g key={k}>
                <rect x={x - 32} y={y - 24} width="64" height="48" rx="3" className="fig-paper fig-ink" strokeWidth="1.2" />
                <FileStack
                  x={x - 17}
                  y={y - 14}
                  n={s.state === "offline" && k === 1 ? 2 : 4}
                  fresh={s.state === "offline" && k === 0 ? 2 : s.state === "sync" ? 2 : 0}
                />
                <text x={x} y={y + 40} textAnchor="middle" className="fig-small fig-muted">
                  {k === 0 ? t.a : t.b}
                </text>
              </g>
            ))}
            {s.state === "offline" && (
              <g>
                <circle cx={ax + 30} cy={y - 24} r="9" className="fig-solid" />
                <text x={ax + 30} y={y - 20.5} textAnchor="middle" className="fig-small fig-inverse">+2</text>
              </g>
            )}
            {s.state === "done" &&
              [ax, bx].map((x) => (
                <g key={x}>
                  <circle cx={x + 30} cy={y - 24} r="9" className="fig-paper fig-ink" strokeWidth="1.2" />
                  <path d={`M${x + 26} ${y - 24} l2.8 2.8 l4.6 -5.2`} className="fig-ink" strokeWidth="1.5" />
                </g>
              ))}
            <text x={s.cx} y="176" textAnchor="middle" className="fig-small">{s.note}</text>
          </g>
        );
      })}
    </Frame>
  );
}

/* ---------- 3 · what a relay sees ---------- */

const relayCopy: Bilingual = {
  en: {
    label: "Fig. 3 · Relays",
    direct: "direct QUIC path, when the devices can reach each other",
    relay: "Relay",
    enc: "MLS-encrypted",
    sees: "sees",
    seesWhat: "peer IDs · addresses · timing",
    cannot: "cannot read",
    cannotWhat: "files · chat · tasks",
    title:
      "Two devices connect directly when they can; otherwise a relay forwards their MLS-encrypted traffic. The relay sees peer IDs, addresses and timing, but cannot read files, chat or tasks.",
    caption:
      "Devices prefer a direct path. When one is not available, a relay forwards ciphertext: it sees connection metadata, never the Circle's content.",
  },
  "zh-Hans": {
    label: "图 3 · 中继",
    direct: "设备能互相连通时，走直连的 QUIC 通道",
    relay: "中继",
    enc: "MLS 加密",
    sees: "能看到",
    seesWhat: "节点 ID · 地址 · 时间",
    cannot: "无法读取",
    cannotWhat: "文件 · 聊天 · 任务",
    title: "两台设备能直连时直接连接；否则由中继转发 MLS 加密的流量。中继能看到节点 ID、地址和时间，但无法读取文件、聊天或任务。",
    caption: "设备优先直连。无法直连时，中继只转发密文：它能看到连接元数据，看不到 Circle 的内容。",
  },
};

function RelayFigure({ locale }: { locale: Locale }) {
  const t = relayCopy[locale];
  const id = "fig-relay";
  return (
    <Frame id={id} label={t.label} caption={t.caption} title={t.title} viewBox="0 0 720 230">
      <path d="M100 112 Q360 6 620 112" className="fig-ink" strokeDasharray="4 4" fill="none" />
      <Packet path="M100 112 Q360 6 620 112" dur="3s" />
      <text x="360" y="44" textAnchor="middle" className="fig-small fig-muted">{t.direct}</text>

      <line x1="140" y1="140" x2="300" y2="140" className="fig-ink" strokeWidth="1.2" />
      <line x1="420" y1="140" x2="580" y2="140" className="fig-ink" strokeWidth="1.2" />
      <Packet path="M140 140 L300 140" dur="2s" />
      <Packet path="M420 140 L580 140" dur="2s" begin="1s" />
      <text x="220" y="130" textAnchor="middle" className="fig-small fig-muted">{t.enc}</text>
      <text x="500" y="130" textAnchor="middle" className="fig-small fig-muted">{t.enc}</text>

      <Device x={90} y={140} name="laptop" sub="maya" />
      <Device x={630} y={140} name="lab-server" sub="leo" />

      <rect x="300" y="114" width="120" height="52" rx="3" className="fig-paper fig-ink" strokeWidth="1.4" />
      <rect x="300" y="114" width="120" height="52" rx="3" fill={`url(#${id}-hatch)`} />
      <rect x="322" y="131" width="76" height="18" className="fig-paper" />
      <text x="360" y="144" textAnchor="middle" className="fig-label fig-strong fig-caps">{t.relay}</text>

      <line x1="360" y1="166" x2="360" y2="180" className="fig-faint" />
      <text x="352" y="198" textAnchor="end" className="fig-small fig-muted fig-caps">{t.sees}</text>
      <text x="368" y="198" className="fig-small">{t.seesWhat}</text>
      <text x="352" y="218" textAnchor="end" className="fig-small fig-muted fig-caps">{t.cannot}</text>
      <rect x="366" y="207" width="136" height="15" fill={`url(#${id}-dots)`} />
      <text x="370" y="218" className="fig-small fig-strike">{t.cannotWhat}</text>
    </Frame>
  );
}

/* ---------- 4 · people and agents around one Circle ---------- */

const agentsCopy: Bilingual = {
  en: {
    label: "Fig. 1 · One Circle",
    core: "Circle",
    coreSub: "folder · chat · tasks",
    title:
      "Five devices owned by four people surround one Circle. Each device hosts its own agents: Claude on suzy's MacBook, Suzent and Hermes on her Home Mini, Codex on maya's Studio PC, Pi on alex's ThinkPad and OpenClaw on leo's Lab Server. All share one folder, chat and task board.",
    caption:
      "Four people, five machines, six agents. Each agent runs on the device that hosts it, and everyone, human or agent, works in the same folder, chat, and task board.",
  },
  "zh-Hans": {
    label: "图 1 · 同一个 Circle",
    core: "Circle",
    coreSub: "文件夹 · 聊天 · 任务",
    title:
      "四个人的五台设备围绕同一个 Circle。每台设备托管自己的智能体：suzy 的 MacBook 上有 Claude，Home Mini 上有 Suzent 和 Hermes，maya 的 Studio PC 上有 Codex，alex 的 ThinkPad 上有 Pi，leo 的 Lab Server 上有 OpenClaw。所有人共用一个文件夹、聊天和任务板。",
    caption: "四个人、五台机器、六个智能体。每个智能体运行在托管它的设备上，人和智能体都在同一个文件夹、聊天和任务板里工作。",
  },
};

function AgentsFigure({ locale }: { locale: Locale }) {
  const t = agentsCopy[locale];
  const id = "fig-agents";
  const cx = 360;
  const cy = 178;
  const devices = [
    { x: 140, y: 58, name: "MacBook", sub: "suzy · laptop", agents: ["claude"] },
    { x: 580, y: 58, name: "Home Mini", sub: "suzy · 24/7 node", agents: ["suzent", "hermes"] },
    { x: 92, y: 250, name: "Studio PC", sub: "maya", agents: ["codex"] },
    { x: 628, y: 250, name: "ThinkPad", sub: "alex", agents: ["pi"] },
    { x: 360, y: 330, name: "Lab Server", sub: "leo", agents: ["openclaw"] },
  ];
  return (
    <Frame id={id} label={t.label} caption={t.caption} title={t.title} viewBox="0 0 720 390">
      <circle cx={cx} cy={cy} r="132" className="fig-faint" strokeDasharray="1 4" fill="none" />
      <circle cx={cx} cy={cy} r="104" className="fig-faint" fill="none" />
      {devices.map((d, i) => (
        <g key={d.name}>
          <line x1={d.x} y1={d.y} x2={cx} y2={cy} className="fig-ink" strokeWidth="0.9" strokeDasharray="3 3" />
          <Packet path={`M${d.x} ${d.y} L${cx} ${cy}`} dur="2.6s" begin={`${i * 0.5}s`} />
          <Packet path={`M${cx} ${cy} L${d.x} ${d.y}`} dur="2.6s" begin={`${i * 0.5 + 1.3}s`} r={2} />
        </g>
      ))}
      <circle cx={cx} cy={cy} r="72" className="fig-paper fig-ink" strokeWidth="1.6" />
      <circle cx={cx} cy={cy} r="64" fill={`url(#${id}-dots)`} />
      <rect x={cx - 66} y={cy - 18} width="132" height="36" className="fig-paper" />
      <text x={cx} y={cy - 2} textAnchor="middle" className="fig-title">{t.core}</text>
      <text x={cx} y={cy + 12} textAnchor="middle" className="fig-small fig-muted">{t.coreSub}</text>
      {devices.map((d) => (
        <g key={d.name}>
          <Device x={d.x} y={d.y} name={d.name} sub={d.sub} w={124} />
          {d.agents.map((a, k) => (
            <AgentChip
              key={a}
              x={d.x + (k - (d.agents.length - 1) / 2) * 84}
              y={d.y + 32}
              handle={a}
            />
          ))}
        </g>
      ))}
    </Frame>
  );
}

/* ---------- 5 · a call is only intent ---------- */

const callCopy: Bilingual = {
  en: {
    label: "Fig. 2 · A call is only intent",
    channel: "# research-lab",
    who: "maya",
    l1: "@claude summarize",
    l2: "the meeting notes",
    rule: "each device checks its own ~/.enoxian/agents.toml",
    r1: "claude · push",
    r2: "claude · pull",
    r3: "no claude configured",
    s1: "runs",
    s2: "no auto-run",
    s3: "ignores",
    history: "History",
    proposal: "proposal 7f3a",
    revert: "↺ revert",
    title:
      "maya writes '@claude summarize the meeting notes' in chat. Each device decides locally: the MacBook has Claude with push enabled and runs it; the Home Mini has Claude on pull and does not auto-run; the Studio PC has no Claude and ignores it. The run writes notes/summary.md, recorded as a revertible proposal.",
    caption:
      "An @call reaches every device, but each one decides for itself whether to run anything. The resulting edit is attributed and can be reverted.",
  },
  "zh-Hans": {
    label: "图 2 · 呼叫只是意图",
    channel: "# research-lab",
    who: "maya",
    l1: "@claude 总结一下",
    l2: "会议笔记",
    rule: "每台设备检查自己的 ~/.enoxian/agents.toml",
    r1: "claude · push",
    r2: "claude · pull",
    r3: "未配置 claude",
    s1: "运行",
    s2: "不自动运行",
    s3: "忽略",
    history: "历史",
    proposal: "提案 7f3a",
    revert: "↺ 回滚",
    title:
      "maya 在聊天里写“@claude 总结一下会议笔记”。每台设备在本地决定：MacBook 上的 Claude 开启了 push，于是运行；Home Mini 上的 Claude 是 pull，不自动运行；Studio PC 没有 Claude，直接忽略。运行结果写入 notes/summary.md，并记录为可回滚的提案。",
    caption: "@呼叫会到达每台设备，但是否运行由每台设备自己决定。产生的修改有署名，并且可以回滚。",
  },
};

function CallFigure({ locale }: { locale: Locale }) {
  const t = callCopy[locale];
  const id = "fig-call";
  const lanes = [
    { y: 54, name: "MacBook", owner: "suzy", rule: t.r1, status: t.s1, on: true },
    { y: 128, name: "Home Mini", owner: "suzy", rule: t.r2, status: t.s2, on: false },
    { y: 202, name: "Studio PC", owner: "maya", rule: t.r3, status: t.s3, on: false },
  ];
  return (
    <Frame id={id} label={t.label} caption={t.caption} title={t.title} viewBox="0 0 720 250">
      {/* chat message */}
      <text x="20" y="96" className="fig-small fig-muted">{t.channel}</text>
      <circle cx="32" cy="124" r="11" className="fig-paper fig-ink" />
      <text x="32" y="128" textAnchor="middle" className="fig-small fig-strong">M</text>
      <rect x="50" y="104" width="160" height="44" rx="8" className="fig-surface" />
      <text x="62" y="122" className="fig-label fig-strong">{t.l1}</text>
      <text x="62" y="139" className="fig-label">{t.l2}</text>

      {lanes.map((l, i) => (
        <g key={l.name}>
          <path
            d={`M212 126 C240 126 240 ${l.y} 268 ${l.y}`}
            className="fig-ink"
            fill="none"
            strokeWidth="1"
            markerEnd={`url(#${id}-arrow)`}
          />
          <Packet path={`M212 126 C240 126 240 ${l.y} 268 ${l.y}`} dur="2.4s" begin={`${i * 0.2}s`} />
          <rect x="272" y={l.y - 23} width="262" height="46" rx="3" className="fig-paper fig-ink" strokeWidth={l.on ? 1.6 : 1} />
          <FolderGlyph x={282} y={l.y - 14} />
          <text x="302" y={l.y - 4} className="fig-label fig-strong">
            {l.name} <tspan className="fig-muted" fontWeight="400">· {l.owner}</tspan>
          </text>
          <text x="302" y={l.y + 12} className="fig-small fig-muted">{l.rule}</text>
          <rect
            x="442"
            y={l.y - 9}
            width="84"
            height="18"
            rx="9"
            className={l.on ? "fig-solid" : "fig-paper fig-ink"}
            strokeWidth="0.9"
          />
          <text
            x="484"
            y={l.y + 3.5}
            textAnchor="middle"
            className={`fig-small fig-caps ${l.on ? "fig-inverse" : "fig-muted"}`}
          >
            {l.status}
          </text>
        </g>
      ))}

      <text x="403" y="20" textAnchor="middle" className="fig-small fig-muted">{t.rule}</text>

      {/* result */}
      <line x1="534" y1="54" x2="560" y2="54" className="fig-ink" markerEnd={`url(#${id}-arrow)`} />
      <rect x="564" y="32" width="144" height="44" rx="3" className="fig-paper fig-ink" strokeWidth="1.2" />
      <FolderGlyph x={573} y={46} />
      <text x="593" y="58" className="fig-label fig-strong">notes/summary.md</text>
      <line x1="636" y1="76" x2="636" y2="102" className="fig-ink" markerEnd={`url(#${id}-arrow)`} />
      <rect x="564" y="106" width="144" height="80" rx="3" className="fig-paper fig-ink" />
      <rect x="564" y="106" width="144" height="80" rx="3" fill={`url(#${id}-dots)`} />
      <rect x="570" y="112" width="132" height="68" className="fig-paper" />
      <text x="576" y="127" className="fig-small fig-muted fig-caps">{t.history}</text>
      <text x="576" y="143" className="fig-small fig-strong">{t.proposal}</text>
      <text x="576" y="157" className="fig-small">claude@macbook</text>
      <text x="576" y="172" className="fig-small">{t.revert}</text>
    </Frame>
  );
}

/* ---------- 6 · scry and veil ---------- */

const veilCopy: Bilingual = {
  en: {
    label: "Fig. 3 · Scry and veil",
    stops: "Question|Draft|Peer replies|Trim|Post",
    c1: "leo|Release Fri 14:00?|Need a DB migration?",
    c2: "behind the veil|Yes, 14:00 works,|and no migration…",
    c3: "maya|14:00 UTC works|for me!",
    c4: "@suzent|Yes, 14:00 works,|keep: migration",
    c5: "@suzent|v0.15 needs no|migration. Restart.",
    title:
      "Timeline of an ambient agent: leo asks a question; @suzent drafts privately behind the veil; maya answers the first half; @suzent trims what she already said; it posts only the missing migration answer.",
    caption:
      "An ambient agent scries the chat and drafts behind a veil, invisible to peers. When a teammate answers first, it trims the draft and posts only what is still missing.",
  },
  "zh-Hans": {
    label: "图 3 · 观察与帷幕",
    stops: "提问|起草|队友回复|删减|发布",
    c1: "leo|周五 14:00 发版？|需要数据库迁移吗？",
    c2: "帷幕之后|可以，14:00 没问题，|而且无需迁移…",
    c3: "maya|14:00 UTC|我这边可以！",
    c4: "@suzent|可以，14:00 没问题|保留：迁移的回答",
    c5: "@suzent|v0.15 无需迁移，|重启即可。",
    title: "环境型智能体的时间线：leo 提问；@suzent 在帷幕后私下起草；maya 回答了前一半；@suzent 删掉她已经说过的部分；只发布缺少的迁移回答。",
    caption: "环境型智能体观察聊天，在队友看不到的帷幕后起草。如果队友先回答了，它会删减草稿，只发布仍然缺少的内容。",
  },
};

function VeilFigure({ locale }: { locale: Locale }) {
  const t = veilCopy[locale];
  const id = "fig-veil";
  const stops = t.stops.split("|");
  const times = ["00s", "01s", "04s", "06s", "08s"];
  const xs = [76, 218, 360, 502, 644];
  const cards = [t.c1, t.c2, t.c3, t.c4, t.c5].map((c) => c.split("|"));
  return (
    <Frame id={id} label={t.label} caption={t.caption} title={t.title} viewBox="0 0 720 220">
      <line x1={xs[0]} y1="46" x2={xs[4]} y2="46" className="fig-ink" />
      <Packet path={`M${xs[0]} 46 L${xs[4]} 46`} dur="5s" r={3.2} />
      {xs.map((x, i) => (
        <g key={x}>
          <text x={x} y="30" textAnchor="middle" className="fig-small fig-muted">{times[i]}</text>
          {i === 4 ? (
            <>
              <circle cx={x} cy="46" r="7" className="fig-paper fig-ink" strokeWidth="1.4" />
              <circle cx={x} cy="46" r="3.5" className="fig-solid" />
            </>
          ) : (
            <circle cx={x} cy="46" r="5" className="fig-solid" />
          )}
          <text x={x} y="70" textAnchor="middle" className={`fig-label ${i === 4 ? "fig-strong" : ""}`}>
            {stops[i]}
          </text>
          <line x1={x} y1="78" x2={x} y2="94" className="fig-faint" />
          <g>
            <rect
              x={x - 68}
              y="96"
              width="136"
              height="78"
              rx="4"
              className={i === 0 || i === 2 ? "fig-surface" : "fig-paper fig-ink"}
              strokeWidth={i === 4 ? 1.8 : 1}
              strokeDasharray={i === 1 || i === 3 ? "3 3" : undefined}
            />
            {(i === 1 || i === 3) && (
              <rect x={x - 68} y="96" width="136" height="78" rx="4" fill={`url(#${id}-dots)`} />
            )}
            <text x={x - 58} y="114" className="fig-small fig-muted fig-caps">{cards[i][0]}</text>
            <text x={x - 58} y="136" className={`fig-small ${i === 3 ? "fig-strike" : ""}`}>{cards[i][1]}</text>
            <text x={x - 58} y="152" className="fig-small">{cards[i][2]}</text>
          </g>
        </g>
      ))}
      <text x="360" y="204" textAnchor="middle" className="fig-small fig-muted">
        {locale === "zh-Hans" ? "直接的 @呼叫 永远不进帷幕" : "direct @calls are never veiled"}
      </text>
    </Frame>
  );
}

/* ---------- registry ---------- */

export const figures: Record<string, (props: { locale: Locale }) => ReactNode> = {
  topology: TopologyFigure,
  offline: OfflineFigure,
  relay: RelayFigure,
  agents: AgentsFigure,
  call: CallFigure,
  veil: VeilFigure,
};
