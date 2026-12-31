"use client";
import { useState, useEffect, useRef } from "react";
import Link from "next/link";
import clsx from "clsx";
import { SiteNav } from "../site-nav";
import { localePath, type Locale } from "@/lib/locales";
import { CircleHeroCanvas, type CircleHeroCopy } from "./CircleHeroCanvas";
import { CircleBadge } from "./CircleBadge";
import { CircleHalftoneEmblem } from "./CircleHalftoneEmblem";
import { HalftoneLink } from "./HalftoneAction";
import { AsciiFieldCanvas } from "./AsciiFieldCanvas";
import {
  AsciiReel,
  ASCII_BRAILLE_SPINNER,
  DotStatus,
} from "./AsciiPrimitives";
import { AgentMark } from "./AgentMark";
import styles from "./Home.module.css";

const UNIX_INSTALL =
  "curl -fsSL https://github.com/suzent/enoxian/releases/latest/download/install.sh | sh";
const WIN_INSTALL =
  "irm https://github.com/suzent/enoxian/releases/latest/download/install.ps1 | iex";

type VeilCaseKey = "edit" | "drop" | "post";

type DeviceKind = "laptop" | "mini" | "desktop" | "server";

function DeviceIcon({ kind }: { kind: DeviceKind }) {
  if (kind === "laptop") {
    return (
      <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.35" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        <rect x="2.5" y="3" width="11" height="7.5" rx="1.2" />
        <path d="M1.2 12.75h13.6" />
      </svg>
    );
  }
  if (kind === "mini") {
    return (
      <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.35" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        <rect x="2" y="5" width="12" height="6" rx="2" />
        <circle cx="11.2" cy="8" r="0.8" fill="currentColor" stroke="none" />
        <path d="M4.8 8h3.2" />
      </svg>
    );
  }
  if (kind === "desktop") {
    return (
      <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.35" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        <rect x="2" y="2.5" width="12" height="8" rx="1.4" />
        <path d="M8 10.5v2.75M5.25 13.25h5.5" />
      </svg>
    );
  }
  return (
    <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.35" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <rect x="2.5" y="2.5" width="11" height="4.5" rx="1.2" />
      <rect x="2.5" y="9" width="11" height="4.5" rx="1.2" />
      <circle cx="11" cy="4.75" r="0.7" fill="currentColor" stroke="none" />
      <circle cx="11" cy="11.25" r="0.7" fill="currentColor" stroke="none" />
    </svg>
  );
}

const VEIL_ORDER: VeilCaseKey[] = ["edit", "drop", "post"];

interface ConceptItem {
  img: string;
  word: string;
  desc: string;
  anchor: string;
}

interface SurfaceItem {
  title: string;
  desc: string;
}

interface TrustItem {
  tag: string;
  title: string;
  desc: string;
}

interface VeilCase {
  tab: string;
  interruptionWho: string;
  interruptionHandle: string;
  interruptionTime: string;
  interruptionText: string;
  /** Timeline labels for steps 2 and 3, which differ per scenario. */
  ticks: [string, string];
  observedLine: string;
  holdBadge: string;
  holdReason: string;
  finalActionBadge: string;
  strikeDraft?: string;
  finalDraft: string;
  chatOutcomeWho?: string;
  chatOutcomeText: string;
  chatTrace: string;
  sheetFooter: string;
  presenceDone: string;
}

const COPY: Record<
  Locale,
  {
    kicker: string;
    title: string;
    lead: string;
    ctaStart: string;
    ctaDocs: string;
    copy: string;
    copied: string;
    circle: CircleHeroCopy;

    conceptsEyebrow: string;
    glossaryLink: string;
    concepts: [ConceptItem, ConceptItem, ConceptItem, ConceptItem];

    meshEyebrow: string;
    meshTitle: string;
    meshLead: string;
    meshHint: string;
    meshDirect: string;
    users: [
      {
        initial: string;
        name: string;
        badge: string;
        devices: { title: string; net: string; kind: DeviceKind; agents: string[] }[];
      },
      {
        initial: string;
        name: string;
        badge: string;
        devices: { title: string; net: string; kind: DeviceKind; agents: string[] }[];
      },
      {
        initial: string;
        name: string;
        badge: string;
        devices: { title: string; net: string; kind: DeviceKind; agents: string[] }[];
      },
      {
        initial: string;
        name: string;
        badge: string;
        devices: { title: string; net: string; kind: DeviceKind; agents: string[] }[];
      },
    ];
    hubTitle: string;
    hubSub: string;
    legend: { people: string; devices: string; agents: string };
    busTags: [string, string, string];
    surfacesTitle: string;
    surfaces: [SurfaceItem, SurfaceItem, SurfaceItem, SurfaceItem];

    veilEyebrow: string;
    veilTitle: string;
    veilLead: string;
    veilPromptLabel: string;
    playLabel: string;
    pauseLabel: string;
    replayLabel: string;
    /** Timeline labels for steps 0, 1 and 4 (steps 2 and 3 come from the scenario). */
    tickLabels: [string, string, string];
    roomChannel: string;
    roomMembers: string;
    veilOwner: string;
    veilBadge: string;
    initialQText: string;
    listeningBadge: string;
    listeningText: string;
    draftStageBadge: string;
    draftStartedLog: string;
    presenceListening: string;
    presenceDrafting: string;
    presenceHolding: string;
    presenceChecking: string;
    initialDraftText: string;
    veilCases: Record<VeilCaseKey, VeilCase>;

    trustEyebrow: string;
    trustTitle: string;
    trustLead: string;
    trustSecurityLink: string;
    trustPlateCaption: string;
    trustItems: [TrustItem, TrustItem, TrustItem];

    quickItems: [
      { cmd: string; label: string },
      { cmd: string; label: string },
      { cmd: string; label: string },
    ];
    closingTitle: string;
    closingLead: string;
  }
> = {
  en: {
    kicker: "Peer-to-peer collaboration · Open source",
    title: "Where humans and\nagents collaborate.",
    lead: "One peer-to-peer folder, chat, and task board shared across your team's machines—with every local agent in the Circle.",
    ctaStart: "Get Started",
    ctaDocs: "Docs",
    copy: "Copy",
    copied: "Copied",
    circle: {
      circle: "CIRCLE · research-lab",
      sharedFolder: "same folder on every device",
      offlineTag: "offline · editing locally",
      ariaLabel:
        "Five devices on a ring, each linked directly to every other. The animation loops through five scenes: peer-to-peer sync, an agent handing work to an agent on another machine, an agent adapting a veiled draft, a file lock, and an offline device merging its edits when it returns.",
      scenes: [
        { chip: "Sync", caption: "Every device syncs the shared folder directly, peer to peer." },
        { chip: "Call", caption: "@claude on MacBook calls @codex on Maya's PC to check step 3." },
        { chip: "Scry", caption: "@suzent drafts behind a veil and posts only what's missing." },
        { chip: "Bind", caption: "@pi locks config.toml; @openclaw waits until release." },
        { chip: "Offline", caption: "MacBook edits offline; queued writes merge on reconnect." },
      ],
      offlineBack: "Back online: queued edits merge across every device, no conflicts.",
      says: {
        claudeDrafting: "@claude drafting plan.md",
        mentionCodex: "@codex check step 3",
        codexWoke: "@codex answers",
        question: "release at 14:00?",
        suzentDrafting: "@suzent drafting · veiled",
        mayaReply: "14:00 works",
        held: "held · chat moved",
        postsRest: "posts only what's new",
        restAnswer: "no DB migration",
        piLocks: "@pi binds config.toml",
        clawWaits: "@openclaw waits",
        clawEdits: "@openclaw's turn",
        queued: "{n} queued",
        merged: "merged · clean",
      },
    },

    conceptsEyebrow: "Core Vocabulary",
    glossaryLink: "Glossary →",
    concepts: [
      {
        img: "/img/landing/circle.webp",
        word: "Circle",
        desc: "Shared folder, chat, and tasks synced peer to peer across devices.",
        anchor: "#mesh",
      },
      {
        img: "/img/landing/call.webp",
        word: "Call",
        desc: "Name any agent with @ to wake it directly on its host machine.",
        anchor: "#trust",
      },
      {
        img: "/img/landing/scry.webp",
        word: "Scry",
        desc: "Read unaddressed Circle chat quietly and chime in only when useful.",
        anchor: "#veil",
      },
      {
        img: "/img/landing/veil.webp",
        word: "Veil",
        desc: "Draft privately first—edit, withdraw, or post only what's new.",
        anchor: "#veil",
      },
    ],

    meshEyebrow: "01 · CIRCLE",
    meshTitle: "Four Collaborators. Five Machines. Six Agents.",
    meshLead:
      "Every device keeps a full local copy and syncs directly over encrypted P2P—no central server.",
    meshHint: "Hover or focus a peer to trace sync",
    meshDirect: "QUIC direct",
    users: [
      {
        initial: "S",
        name: "suzy",
        badge: "2 linked devices",
        devices: [
          { title: "MacBook", net: "laptop", kind: "laptop", agents: ["@claude"] },
          { title: "Home Mini", net: "24/7 node", kind: "mini", agents: ["@suzent", "@hermes"] },
        ],
      },
      {
        initial: "M",
        name: "maya",
        badge: "peer",
        devices: [{ title: "Studio PC", net: "workstation", kind: "desktop", agents: ["@codex"] }],
      },
      {
        initial: "A",
        name: "alex",
        badge: "peer",
        devices: [{ title: "ThinkPad", net: "linux", kind: "laptop", agents: ["@pi"] }],
      },
      {
        initial: "L",
        name: "leo",
        badge: "peer",
        devices: [{ title: "Lab Server", net: "gpu host", kind: "server", agents: ["@openclaw"] }],
      },
    ],
    hubTitle: "CIRCLE · research-lab",
    hubSub: "Direct encrypted sync of ~/enoxian/research-lab",
    legend: { people: "people", devices: "devices", agents: "agents" },
    busTags: ["Direct QUIC", "E2E encrypted", "Offline-ready"],
    surfacesTitle: "Inside every Circle",
    surfaces: [
      {
        title: "Shared folder",
        desc: "Ordinary local files; edit with any tool and sync automatically.",
      },
      {
        title: "Chat & files",
        desc: "One timeline for people and agents, with @calls and attachments.",
      },
      {
        title: "Tasks & locks",
        desc: "Claim tasks and lock sensitive files so parallel edits don't collide.",
      },
      {
        title: "Revertible history",
        desc: "Every write is an attributed proposal you can undo in one click.",
      },
    ],

    veilEyebrow: "02 · SCRY & VEIL",
    veilTitle: "Draft Behind a Veil—Post Only What's New",
    veilLead:
      "Agents read Circle chat quietly and draft locally first. If a teammate answers before they send, they edit, drop, or post as-is.",
    veilPromptLabel: "Scenario",
    playLabel: "▶ Play",
    pauseLabel: "❚❚ Pause",
    replayLabel: "↻ Replay",
    tickLabels: ["00s · Question", "01s · Draft", "08s · Output"],
    roomChannel: "# research-lab",
    roomMembers: "4 peers · @suzent",
    veilOwner: "suzy@home-mini › suzent",
    veilBadge: "Behind the veil",
    initialQText: "Should Friday's release cut at 14:00 UTC, and do we need a DB migration?",
    listeningBadge: "SCRYING",
    listeningText: "Reading #research-lab quietly before deciding whether to draft.",
    draftStageBadge: "DRAFTING",
    draftStartedLog: "Drafting reply locally — invisible to peers.",
    presenceListening: "@suzent listening quietly in #research-lab",
    presenceDrafting: "@suzent drafting behind the veil (invisible to peers)",
    presenceHolding: "@suzent paused its draft — chat moved",
    presenceChecking: "@suzent checking Circle — still quiet",
    initialDraftText:
      "Yes—14:00 UTC works, and v0.15 needs no schema migration, only a binary restart.",
    veilCases: {
      edit: {
        tab: "Edit · partial reply",
        interruptionWho: "maya",
        interruptionHandle: "maya@studio-pc",
        interruptionTime: "00:04s",
        interruptionText: "14:00 UTC works for me!",
        ticks: ["04s · Peer replies", "06s · Hold"],
        observedLine: "Saw maya@studio-pc reply in #research-lab.",
        holdBadge: "HELD · CHAT MOVED",
        holdReason: "Maya confirmed 14:00 UTC—only the DB migration question remains.",
        finalActionBadge: "EDITED & SENT",
        strikeDraft: "Yes—14:00 UTC works, and...",
        finalDraft:
          "On the DB side: v0.15 needs no schema migration—just restart the binary.",
        chatOutcomeWho: "suzy@home-mini › suzent",
        chatOutcomeText:
          "On the DB side: v0.15 needs no schema migration—just restart the binary.",
        chatTrace: "veil · trimmed after maya's reply",
        sheetFooter: "← Delivered to #research-lab",
        presenceDone: "@suzent trimmed its draft and posted only the new part",
      },
      drop: {
        tab: "Drop · full reply",
        interruptionWho: "alex",
        interruptionHandle: "alex@thinkpad",
        interruptionTime: "00:04s",
        interruptionText: "14:00 UTC is set, and no DB migration is needed for v0.15.",
        ticks: ["04s · Peer replies", "06s · Hold"],
        observedLine: "Saw alex@thinkpad reply in #research-lab.",
        holdBadge: "HELD · CHAT MOVED",
        holdReason: "Alex answered both parts while @suzent was drafting.",
        finalActionBadge: "DROPPED SILENTLY",
        strikeDraft:
          "Yes—14:00 UTC works, and v0.15 needs no schema migration, only a binary restart.",
        finalDraft: "Withdrawn — nothing new to add.",
        chatOutcomeText: "@suzent withdrew its draft behind the veil — zero duplicate reply",
        chatTrace: "veil · withdrawn silently",
        sheetFooter: "× Kept behind the veil",
        presenceDone: "@suzent stayed silent — chat stayed clean",
      },
      post: {
        tab: "Post · quiet chat",
        interruptionWho: "Circle",
        interruptionHandle: "no new messages",
        interruptionTime: "00:04s",
        interruptionText: "4s elapsed · chat stayed quiet",
        ticks: ["04s · Quiet chat", "06s · Clear"],
        observedLine: "No other peers replied while drafting.",
        holdBadge: "VEIL CHECK · CLEAR",
        holdReason: "Timeline unchanged since turn started.",
        finalActionBadge: "SENT AS-IS",
        finalDraft:
          "Yes—14:00 UTC works, and v0.15 needs no schema migration, only a binary restart.",
        chatOutcomeWho: "suzy@home-mini › suzent",
        chatOutcomeText:
          "Yes—14:00 UTC works, and v0.15 needs no schema migration, only a binary restart.",
        chatTrace: "veil · posted as drafted",
        sheetFooter: "← Delivered as-is to #research-lab",
        presenceDone: "@suzent posted its draft cleanly",
      },
    },

    trustEyebrow: "03 · SECURITY & LOCAL CONTROL",
    trustTitle: "Encrypted in Transit. Controlled on Your Machine.",
    trustLead:
      "Your files stay local, relays see only ciphertext, and each device decides which agents can answer a call.",
    trustSecurityLink: "Security model →",
    trustPlateCaption: "MLS E2EE · BLIND RELAYS · LOCAL agents.toml · OFFLINE CRDT",
    trustItems: [
      {
        tag: "QUIC · MLS",
        title: "End-to-end encrypted",
        desc: "Peers connect directly over authenticated QUIC; fallback relays forward encrypted frames without Circle keys.",
      },
      {
        tag: "LOCAL POLICY",
        title: "Explicit agent consent",
        desc: "Remote @calls only express intent—your machine's agents.toml decides which local agents may wake and run.",
      },
      {
        tag: "OFFLINE · CRDT",
        title: "Works offline, converges cleanly",
        desc: "Keep editing without a connection; queued file and chat updates merge automatically when peers reconnect.",
      },
    ],
    quickItems: [
      { cmd: "enox init --name research-lab", label: "1 · Create a Circle" },
      { cmd: "enox link", label: "2 · Link your devices" },
      { cmd: "enox invite research-lab", label: "3 · Invite collaborators" },
    ],
    closingTitle: "Start Your First Circle",
    closingLead:
      "Install enox, link your machines, and invite your team—local agents join right away.",
  },

  "zh-Hans": {
    kicker: "点对点协作网络 · 开源",
    title: "人与智能体，\n并肩协作。",
    lead: "把团队成员、各自设备与本机智能体直接连进同一个点对点共享工作区，无需中心服务器。",
    ctaStart: "快速开始",
    ctaDocs: "文档",
    copy: "复制",
    copied: "已复制",
    circle: {
      circle: "CIRCLE · research-lab",
      sharedFolder: "每台设备上都是同一个文件夹",
      offlineTag: "离线 · 本地照常编辑",
      ariaLabel:
        "五台设备围成一圈，两两直连。动画循环播放五个场景：点对点同步、智能体跨机接力、隐纱后改写草稿、文件锁，以及离线设备重连合并改动。",
      scenes: [
        { chip: "同步", caption: "每台设备直接点对点同步同一个共享文件夹。" },
        { chip: "Call", caption: "MacBook 上的 @claude 点名 Maya 电脑上的 @codex 核对第 3 步。" },
        { chip: "Scry", caption: "@suzent 在隐纱后起草，只补充同伴没提到的部分。" },
        { chip: "锁定", caption: "@pi 锁定 config.toml，@openclaw 等待释放后再编辑。" },
        { chip: "离线", caption: "MacBook 离线照常编辑，重连后自动无冲突合并。" },
      ],
      offlineBack: "重新连上：本地改动自动合并到所有设备，无冲突。",
      says: {
        claudeDrafting: "@claude 正在写 plan.md",
        mentionCodex: "@codex 核对第 3 步",
        codexWoke: "@codex 已唤醒",
        question: "14:00 发版？",
        suzentDrafting: "@suzent 隐纱起草中",
        mayaReply: "14:00 可以",
        held: "挂起 · 有人先答了",
        postsRest: "只补充新信息",
        restAnswer: "无需数据库迁移",
        piLocks: "@pi 锁定 config.toml",
        clawWaits: "@openclaw 等待中",
        clawEdits: "轮到 @openclaw",
        queued: "暂存 {n} 处",
        merged: "已合并 · 无冲突",
      },
    },

    conceptsEyebrow: "核心概念",
    glossaryLink: "词汇表 →",
    concepts: [
      {
        img: "/img/landing/circle.webp",
        word: "Circle",
        desc: "跨设备点对点同步的共享文件夹、聊天与任务板。",
        anchor: "#mesh",
      },
      {
        img: "/img/landing/call.webp",
        word: "Call",
        desc: "用 @ 点名智能体，直接在其所在设备上唤醒响应。",
        anchor: "#trust",
      },
      {
        img: "/img/landing/scry.webp",
        word: "Scry",
        desc: "静默旁听群聊中未点名的消息，自主判断是否介入。",
        anchor: "#veil",
      },
      {
        img: "/img/landing/veil.webp",
        word: "Veil",
        desc: "发送前的私密草稿缓冲层——有人抢先回答时改写或撤回。",
        anchor: "#veil",
      },
    ],

    meshEyebrow: "01 · CIRCLE",
    meshTitle: "四位协作者，五台设备，六个智能体。",
    meshLead:
      "每台设备保存完整本地副本，端到端加密直连同步，中间没有中心服务器。",
    meshHint: "悬停或聚焦任意成员查看直连路径",
    meshDirect: "QUIC 直连",
    users: [
      {
        initial: "S",
        name: "suzy",
        badge: "已串联 2 台设备",
        devices: [
          { title: "MacBook", net: "随身笔记本", kind: "laptop", agents: ["@claude"] },
          { title: "Home Mini", net: "常驻主机", kind: "mini", agents: ["@suzent", "@hermes"] },
        ],
      },
      {
        initial: "M",
        name: "maya",
        badge: "协作者",
        devices: [{ title: "Studio PC", net: "工作站", kind: "desktop", agents: ["@codex"] }],
      },
      {
        initial: "A",
        name: "alex",
        badge: "协作者",
        devices: [{ title: "ThinkPad", net: "Linux", kind: "laptop", agents: ["@pi"] }],
      },
      {
        initial: "L",
        name: "leo",
        badge: "协作者",
        devices: [{ title: "Lab Server", net: "算力节点", kind: "server", agents: ["@openclaw"] }],
      },
    ],
    hubTitle: "CIRCLE · research-lab",
    hubSub: "端到端加密点对点同步 ~/enoxian/research-lab",
    legend: { people: "位成员", devices: "台设备", agents: "个智能体" },
    busTags: ["QUIC 直连", "端到端加密", "离线可用"],
    surfacesTitle: "每个 Circle 内置四项共享能力",
    surfaces: [
      {
        title: "共享文件夹",
        desc: "本地真实目录，沿用任意编辑器，改动自动同步。",
      },
      {
        title: "聊天与附件",
        desc: "人与智能体共用一条时间线，支持 @点名 与文件附件。",
      },
      {
        title: "任务与文件锁",
        desc: "认领任务并锁定关键文件，避免并行编辑互相覆盖。",
      },
      {
        title: "可回滚历史",
        desc: "每次写入均记录来源归属，随时可一键撤销。",
      },
    ],

    veilEyebrow: "02 · SCRY 与 VEIL",
    veilTitle: "先在隐纱后起草，确认无人抢答再开口",
    veilLead:
      "智能体静默观察群聊，先在本机草拟。若期间已有同伴作答，它会在发出前自动删重改写、静默撤回或直接补充。",
    veilPromptLabel: "切换场景",
    playLabel: "▶ 播放",
    pauseLabel: "❚❚ 暂停",
    replayLabel: "↻ 重播",
    tickLabels: ["00s · 提问", "01s · 起草", "08s · 输出"],
    roomChannel: "# research-lab",
    roomMembers: "4 位成员 · @suzent",
    veilOwner: "suzy@home-mini › suzent",
    veilBadge: "隐纱幕后",
    initialQText: "周五发版定在 14:00 UTC 可以吗？这次需要跑数据库迁移吗？",
    listeningBadge: "静默观察",
    listeningText: "正在静默阅读 #research-lab，判断是否需要起草补充。",
    draftStageBadge: "隐纱起草中",
    draftStartedLog: "在本机隐纱后起草回复，对外不可见。",
    presenceListening: "@suzent 正在静默观察 #research-lab",
    presenceDrafting: "@suzent 正在隐纱后起草回复（同伴不可见）",
    presenceHolding: "@suzent 已暂停草稿 — 群聊有新消息",
    presenceChecking: "@suzent 正在复核群聊 — 无人抢答",
    initialDraftText:
      "14:00 UTC 可以；另外 v0.15 不需要数据库迁移，直接重启二进制即可。",
    veilCases: {
      edit: {
        tab: "改写 · 答了一半",
        interruptionWho: "maya",
        interruptionHandle: "maya@studio-pc",
        interruptionTime: "00:04s",
        interruptionText: "14:00 UTC 我这边没问题！",
        ticks: ["04s · 同伴发言", "06s · 自动挂起"],
        observedLine: "检测到 maya@studio-pc 在群聊中发言。",
        holdBadge: "自动挂起 · 群聊有新消息",
        holdReason: "Maya 已确认发版时间，仅剩“数据库迁移”一半未答。",
        finalActionBadge: "删重后发送",
        strikeDraft: "14:00 UTC 可以；另外……",
        finalDraft: "补充数据库部分：v0.15 无需迁移表结构，直接重启即可。",
        chatOutcomeWho: "suzy@home-mini › suzent",
        chatOutcomeText: "补充数据库部分：v0.15 无需迁移表结构，直接重启即可。",
        chatTrace: "veil · 已对照 maya 的回复删去重复部分",
        sheetFooter: "← 已发送至 #research-lab",
        presenceDone: "@suzent 已删重并仅补充剩余问题",
      },
      drop: {
        tab: "撤回 · 已答完整",
        interruptionWho: "alex",
        interruptionHandle: "alex@thinkpad",
        interruptionTime: "00:04s",
        interruptionText: "14:00 UTC 定了，而且 v0.15 不需要跑数据库迁移。",
        ticks: ["04s · 同伴发言", "06s · 自动挂起"],
        observedLine: "检测到 alex@thinkpad 在群聊中发言。",
        holdBadge: "自动挂起 · 群聊有新消息",
        holdReason: "起草期间 Alex 已完整回答两个问题。",
        finalActionBadge: "静默撤回",
        strikeDraft:
          "14:00 UTC 可以；另外 v0.15 不需要数据库迁移，直接重启二进制即可。",
        finalDraft: "无新增信息，草稿直接丢弃。",
        chatOutcomeText: "@suzent 在隐纱后静默撤回草稿 — 零重复抢答",
        chatTrace: "veil · 静默撤回",
        sheetFooter: "× 留在隐纱后，未打扰群聊",
        presenceDone: "@suzent 保持静默，群聊保持清爽",
      },
      post: {
        tab: "原样发 · 无人抢答",
        interruptionWho: "Circle",
        interruptionHandle: "无新消息",
        interruptionTime: "00:04s",
        interruptionText: "4 秒过去 · 群聊无人抢答",
        ticks: ["04s · 无人发言", "06s · 复核通过"],
        observedLine: "起草期间没有其他成员发言。",
        holdBadge: "复核通过 · 可发送",
        holdReason: "时间线未发生变化，无需改写。",
        finalActionBadge: "原样发出",
        finalDraft:
          "14:00 UTC 可以；另外 v0.15 不需要数据库迁移，直接重启二进制即可。",
        chatOutcomeWho: "suzy@home-mini › suzent",
        chatOutcomeText:
          "14:00 UTC 可以；另外 v0.15 不需要数据库迁移，直接重启二进制即可。",
        chatTrace: "veil · 按原稿发出",
        sheetFooter: "← 已原样发送至 #research-lab",
        presenceDone: "@suzent 已按原稿发出回复",
      },
    },

    trustEyebrow: "03 · 安全与本地主权",
    trustTitle: "传输全程加密，执行权留在本机",
    trustLead:
      "文件始终保存在本地，中继节点无法窥视明文；远程 @ 点名能否唤醒智能体，完全由本机策略决定。",
    trustSecurityLink: "安全模型 →",
    trustPlateCaption: "MLS 端到端加密 · 盲中继 · 本机 agents.toml · 离线 CRDT",
    trustItems: [
      {
        tag: "QUIC · MLS",
        title: "端到端加密直连",
        desc: "设备间通过认证 QUIC 与 MLS 密钥通信；中继仅转发密文，不持有任何 Circle 密钥。",
      },
      {
        tag: "本机策略",
        title: "智能体白名单授权",
        desc: "群聊里的 @call 仅表达意图，只有在本机 agents.toml 中显式开启的智能体才会被唤醒。",
      },
      {
        tag: "离线 · CRDT",
        title: "断网照常工作，重连无冲突收敛",
        desc: "离线时本地文件与聊天照常编辑，恢复连接后改动自动合并同步，不依赖中心服务器。",
      },
    ],
    quickItems: [
      { cmd: "enox init --name research-lab", label: "1 · 创建 Circle" },
      { cmd: "enox link", label: "2 · 串联个人设备" },
      { cmd: "enox invite research-lab", label: "3 · 邀请协作者" },
    ],
    closingTitle: "开启你的第一个 Circle",
    closingLead:
      "安装 enox，串联你的设备，邀请协作者与本机智能体加入。",
  },
};

export default function Home({ locale }: { locale: Locale }) {
  const t = COPY[locale];
  const [osTab, setOsTab] = useState<"unix" | "win">("unix");
  const [copied, setCopied] = useState(false);
  const [activePeer, setActivePeer] = useState<string | null>(null);
  const [veilCase, setVeilCase] = useState<VeilCaseKey>("edit");
  const [step, setStep] = useState(0);
  const [playing, setPlaying] = useState(false);
  const [typedChars, setTypedChars] = useState(0);
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const veilSectionRef = useRef<HTMLElement | null>(null);
  const veilStartedRef = useRef(false);

  useEffect(() => {
    if (typeof navigator !== "undefined") {
      const platform =
        (navigator as Navigator & { userAgentData?: { platform?: string } })
          .userAgentData?.platform ?? navigator.userAgent;
      if (/Win/i.test(platform)) setOsTab("win");
    }
    const reduced =
      typeof window !== "undefined" &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    if (reduced) {
      veilStartedRef.current = true;
      setPlaying(false);
      setStep(4);
      return () => {
        if (timerRef.current) clearTimeout(timerRef.current);
      };
    }

    // Start the Veil demo when Section 02 enters the viewport so readers see
    // the full chronological sequence instead of arriving after it finished.
    const node = veilSectionRef.current;
    let io: IntersectionObserver | null = null;
    if (node && typeof IntersectionObserver !== "undefined") {
      io = new IntersectionObserver(
        ([entry]) => {
          if (entry.isIntersecting && !veilStartedRef.current) {
            veilStartedRef.current = true;
            setStep(0);
            setPlaying(true);
            io?.disconnect();
          }
        },
        { threshold: 0.15 },
      );
      io.observe(node);
    } else {
      veilStartedRef.current = true;
      setPlaying(true);
    }

    return () => {
      io?.disconnect();
      if (timerRef.current) clearTimeout(timerRef.current);
    };
  }, []);

  // Play the selected scenario through steps 0 -> 4, then pause cleanly at step 4
  // so readers aren't pulled away while inspecting the final output.
  useEffect(() => {
    if (!playing) return;
    if (step >= 4) {
      setPlaying(false);
      return;
    }
    const durations = [1200, 1750, 1400, 1550];
    const id = setTimeout(() => {
      setStep((s) => Math.min(4, s + 1));
    }, durations[step] ?? 1500);
    return () => clearTimeout(id);
  }, [playing, step, veilCase]);

  // Typewriter stream inside the Agent's veiled buffer during step 1
  useEffect(() => {
    const fullLen = t.initialDraftText.length;
    if (step < 1) {
      setTypedChars(0);
      return;
    }
    if (step > 1 || !playing) {
      setTypedChars(fullLen);
      return;
    }
    setTypedChars(8);
    const iv = setInterval(() => {
      setTypedChars((c) => {
        if (c >= fullLen) {
          clearInterval(iv);
          return fullLen;
        }
        return c + 3;
      });
    }, 26);
    return () => clearInterval(iv);
  }, [step, playing, t.initialDraftText]);

  function selectScenario(key: VeilCaseKey) {
    veilStartedRef.current = true;
    setVeilCase(key);
    setStep(0);
    setPlaying(true);
  }

  const cmd = osTab === "unix" ? UNIX_INSTALL : WIN_INSTALL;

  function handleCopy() {
    navigator.clipboard?.writeText(cmd).then(() => {
      setCopied(true);
      if (timerRef.current) clearTimeout(timerRef.current);
      timerRef.current = setTimeout(() => setCopied(false), 1800);
    });
  }

  const activeVeil = t.veilCases[veilCase];
  const tracedUser = activePeer
    ? t.users.find((u) => u.name === activePeer) ?? null
    : null;
  const veilIsHolding = (step === 2 || step === 3) && veilCase !== "post";
  const veilSeamSymbol =
    step === 4
      ? activeVeil.chatOutcomeWho
        ? "←"
        : "×"
      : step === 3 && veilCase === "post"
        ? "✓"
        : veilIsHolding
          ? "‖"
          : step === 1
            ? "→"
            : "◌";
  const sheetBadge =
    step === 0
      ? t.listeningBadge
      : step === 1
        ? t.draftStageBadge
        : step === 2 || step === 3
          ? activeVeil.holdBadge
          : activeVeil.finalActionBadge;
  const sheetTime =
    step === 0 ? "00:00s" : step === 1 ? "00:01s" : step === 2 ? "00:04s" : step === 3 ? "00:06s" : "00:08s";
  const chatPresenceText =
    step === 0
      ? t.presenceListening
      : step === 1
        ? t.presenceDrafting
        : step === 2 || step === 3
          ? veilCase === "post"
            ? t.presenceChecking
            : t.presenceHolding
          : activeVeil.presenceDone;

  return (
    <div className={styles.page}>
      <SiteNav />

      {/* ── HERO ─────────────────────────────────────────────────────── */}
      <section className={styles.hero}>
        <AsciiFieldCanvas variant="hero" className={styles.asciiBackdrop} />
        <div className={styles.heroGrid}>
          <div className={styles.heroCopy}>
            <div className={styles.kicker}>
              <span className={styles.kickerDot} />
              {t.kicker}
            </div>
            <h1 className={styles.heroTitle}>
              {t.title.split("\n").map((line) => (
                <span key={line} className={styles.heroTitleLine}>
                  {line}
                </span>
              ))}
            </h1>
            <p className={styles.heroLead}>{t.lead}</p>

            <div className={styles.installBox}>
              <div className={styles.installTabs}>
                <div className={styles.tabGroup} role="tablist">
                  <button
                    type="button"
                    role="tab"
                    id="install-tab-unix"
                    aria-controls="install-panel"
                    aria-selected={osTab === "unix"}
                    className={clsx(
                      styles.tabBtn,
                      osTab === "unix" && styles.tabBtnActive,
                    )}
                    onClick={() => setOsTab("unix")}
                  >
                    macOS / Linux
                  </button>
                  <button
                    type="button"
                    role="tab"
                    id="install-tab-win"
                    aria-controls="install-panel"
                    aria-selected={osTab === "win"}
                    className={clsx(
                      styles.tabBtn,
                      osTab === "win" && styles.tabBtnActive,
                    )}
                    onClick={() => setOsTab("win")}
                  >
                    Windows PowerShell
                  </button>
                </div>
              </div>
              <div
                className={styles.installCmdRow}
                role="tabpanel"
                id="install-panel"
                aria-labelledby={`install-tab-${osTab}`}
              >
                <code className={styles.installCode}>{cmd}</code>
                <button
                  type="button"
                  className={styles.copyBtn}
                  onClick={handleCopy}
                  aria-live="polite"
                >
                  <span
                    className={styles.copyBtnLabel}
                    style={{ visibility: copied ? "hidden" : "visible" }}
                    aria-hidden={copied}
                  >
                    {t.copy}
                  </span>
                  <span
                    className={styles.copyBtnLabel}
                    style={{ visibility: copied ? "visible" : "hidden" }}
                    aria-hidden={!copied}
                  >
                    {t.copied}
                  </span>
                </button>
              </div>
            </div>

            <div className={styles.heroActions}>
              <HalftoneLink
                href={localePath("/docs/guide/getting-started", locale)}
                className={styles.primaryCta}
              >
                {t.ctaStart} →
              </HalftoneLink>
              <Link
                href={localePath("/docs", locale)}
                className={styles.secondaryCta}
              >
                {t.ctaDocs}
              </Link>
              <a
                href="https://github.com/suzent/enoxian"
                target="_blank"
                rel="noopener noreferrer"
                className={styles.secondaryCta}
              >
                GitHub ↗
              </a>
            </div>
          </div>

          <div className={styles.heroStage}>
            <CircleHeroCanvas copy={t.circle} />
          </div>
        </div>
      </section>

      {/* ── CORE VOCABULARY: 4 visual concept cards ─────────────────── */}
      <section className={styles.conceptsSection} id="concepts" aria-label={t.conceptsEyebrow}>
        <div className={styles.container}>
          <div className={styles.conceptsBar}>
            <span className={styles.conceptsEyebrow}>{t.conceptsEyebrow}</span>
            <Link
              href={localePath("/docs/concepts/concepts", locale)}
              className={styles.conceptsGlossary}
            >
              {t.glossaryLink}
            </Link>
          </div>
          <div className={styles.conceptsGrid}>
            {t.concepts.map((item) => (
              <a
                key={item.word}
                href={item.anchor}
                className={styles.conceptCard}
              >
                <div className={styles.conceptVisual}>
                  <img
                    src={item.img}
                    alt=""
                    className={styles.artworkImg}
                    loading="lazy"
                    decoding="async"
                  />
                </div>
                <div className={styles.conceptHead}>
                  <span className={styles.conceptWord}>{item.word}</span>
                  <span className={styles.conceptArrow} aria-hidden="true">
                    ↓
                  </span>
                </div>
                <p className={styles.conceptDesc}>{item.desc}</p>
              </a>
            ))}
          </div>
        </div>
      </section>

      {/* ── 01. ANATOMY OF A CIRCLE ──────────────────────────────────── */}
      <section className={styles.section} id="mesh">
        <div className={styles.container}>
          <div className={styles.sectionHeader}>
            <div>
              <div className={styles.sectionEyebrow}>{t.meshEyebrow}</div>
              <h2 className={styles.sectionTitle}>{t.meshTitle}</h2>
              <p className={styles.sectionLead}>{t.meshLead}</p>
            </div>
          </div>

          <div
            className={styles.anatomy}
            onMouseLeave={() => setActivePeer(null)}
          >
            <div className={styles.anatomyBar}>
              <div className={styles.anatomyLegend} aria-hidden="true">
                <span>
                  <span className={styles.legendPerson} />
                  {t.users.length} {t.legend.people}
                </span>
                <span>
                  <span className={styles.legendDevice} />
                  {t.users.reduce((n, u) => n + u.devices.length, 0)} {t.legend.devices}
                </span>
                <span>
                  <span className={styles.legendAgent} />
                  {t.users.reduce(
                    (n, u) => n + u.devices.reduce((m, d) => m + d.agents.length, 0),
                    0,
                  )}{" "}
                  {t.legend.agents}
                </span>
              </div>
              <div
                className={clsx(
                  styles.anatomyReadout,
                  tracedUser && styles.anatomyReadoutLive,
                )}
                aria-live="polite"
              >
                {tracedUser ? (
                  <>
                    <AsciiReel
                      frames={ASCII_BRAILLE_SPINNER}
                      mode="loop"
                      className={styles.asciiAccent}
                    />
                    <span className={styles.readoutText}>
                      <strong>{tracedUser.name}</strong> ·{" "}
                      {tracedUser.devices.map((d) => d.title).join(" + ")} ·{" "}
                      {tracedUser.devices.flatMap((d) => d.agents).join(", ")}
                    </span>
                    <span className={styles.readoutTag}>{t.meshDirect}</span>
                  </>
                ) : (
                  <>
                    <span className={styles.readoutDot} aria-hidden="true" />
                    <span className={styles.readoutText}>{t.meshHint}</span>
                  </>
                )}
              </div>
            </div>

            <div className={styles.anatomyBody}>
              <div className={styles.anatomyGroups}>
                {t.users.map((u) => {
                  const isFocused = activePeer === u.name;
                  const isDimmed = activePeer !== null && !isFocused;
                  return (
                    <div
                      key={u.name}
                      className={clsx(
                        styles.personGroup,
                        isFocused && styles.personGroupActive,
                        isDimmed && styles.personGroupDim,
                      )}
                      style={{ flexGrow: u.devices.length }}
                      onMouseEnter={() => setActivePeer(u.name)}
                      onFocus={() => setActivePeer(u.name)}
                      onBlur={() => setActivePeer(null)}
                      tabIndex={0}
                    >
                      <div className={styles.personHead}>
                        <span className={styles.avatarHuman}>{u.initial}</span>
                        <span className={styles.personName}>{u.name}</span>
                        <span className={styles.personBadge}>{u.badge}</span>
                      </div>
                      <div
                        className={
                          u.devices.length > 1
                            ? styles.personBracket
                            : styles.personDrop
                        }
                        aria-hidden="true"
                      />
                      <div className={styles.deviceRow}>
                        {u.devices.map((d) => (
                          <div key={d.title} className={styles.deviceCol}>
                            <div className={styles.deviceNode}>
                              <span className={styles.deviceGlyph} aria-hidden="true">
                                <DeviceIcon kind={d.kind} />
                              </span>
                              <span className={styles.deviceName}>{d.title}</span>
                              <span className={styles.deviceNet}>{d.net}</span>
                              <span className={styles.deviceLiveDot} aria-hidden="true" />
                            </div>
                            <div className={styles.deviceThread}>
                              <span className={styles.conduitPulseDown} aria-hidden="true" />
                              <span className={styles.conduitPulseUp} aria-hidden="true" />
                              <ul className={styles.agentList}>
                                {d.agents.map((a) => (
                                  <li key={a} className={styles.agentItem}>
                                    <AgentMark handle={a} size={15} className={styles.agentLogo} />
                                    {a}
                                  </li>
                                ))}
                              </ul>
                              <span className={styles.busPort} aria-hidden="true" />
                            </div>
                          </div>
                        ))}
                      </div>
                    </div>
                  );
                })}
              </div>

              <div className={styles.circleBus}>
                <div className={styles.busContent}>
                  <div className={styles.busIdentity}>
                    <CircleBadge circleId="research-lab" size={38} active />
                    <div>
                      <div className={styles.busTitle}>{t.hubTitle}</div>
                      <div className={styles.busSub}>{t.hubSub}</div>
                    </div>
                  </div>
                  <div className={styles.busTags}>
                    {t.busTags.map((tag) => (
                      <span key={tag} className={styles.busTag}>
                        {tag}
                      </span>
                    ))}
                  </div>
                </div>
              </div>
            </div>
          </div>

          <h3 className={styles.surfacesTitle}>{t.surfacesTitle}</h3>
          <div className={styles.surfaceGrid}>
            {t.surfaces.map((sf, idx) => (
              <article key={sf.title} className={styles.surfaceCard}>
                <span className={styles.surfaceNum}>0{idx + 1}</span>
                <h4 className={styles.surfaceName}>{sf.title}</h4>
                <p className={styles.surfaceDesc}>{sf.desc}</p>
              </article>
            ))}
          </div>
        </div>
      </section>

      {/* ── 02. VEILED DRAFT PLAYER ──────────────────────────────────── */}
      <section className={styles.section} id="veil" ref={veilSectionRef}>
        <div className={styles.container}>
          <div className={styles.sectionHeader}>
            <div>
              <div className={styles.sectionEyebrow}>{t.veilEyebrow}</div>
              <h2 className={styles.sectionTitle}>{t.veilTitle}</h2>
              <p className={styles.sectionLead}>{t.veilLead}</p>
            </div>
          </div>

          <div className={styles.player}>
            <div className={styles.playerTopBar}>
              <div className={styles.roomChrome}>
                <span className={styles.roomChannel}>{t.roomChannel}</span>
                <div className={styles.roomAvatarStack} aria-hidden="true">
                  {t.users.map((u) => (
                    <span key={u.name} className={styles.roomMiniAvatar}>
                      {u.initial}
                    </span>
                  ))}
                  <span className={styles.roomMiniAgentBadge}>
                    <AgentMark handle="@suzent" size={13} className={styles.miniAgentSvg} />
                  </span>
                </div>
                <span className={styles.roomMembers}>{t.roomMembers}</span>
                <span
                  className={clsx(
                    styles.roomLiveBadge,
                    playing && step < 4 && styles.roomLiveBadgeOn,
                  )}
                >
                  {playing && step < 4 ? (
                    <AsciiReel
                      frames={ASCII_BRAILLE_SPINNER}
                      mode="loop"
                      className={styles.asciiAccent}
                    />
                  ) : (
                    <DotStatus state={step === 4 ? "done" : "open"} size={12} />
                  )}
                  <span>{sheetBadge}</span>
                </span>
              </div>

              <div
                className={styles.scenarioPills}
                role="tablist"
                aria-label={t.veilPromptLabel}
              >
                {VEIL_ORDER.map((key) => {
                  const [action, detail] = t.veilCases[key].tab.split(" · ");
                  return (
                    <button
                      key={key}
                      type="button"
                      role="tab"
                      id={`veil-tab-${key}`}
                      aria-controls="veil-panel"
                      aria-selected={veilCase === key}
                      className={clsx(
                        styles.scenarioPill,
                        veilCase === key && styles.scenarioPillActive,
                      )}
                      onClick={() => selectScenario(key)}
                    >
                      <span className={styles.scenarioPillAction}>{action}</span>
                      <span className={styles.scenarioPillDetail}>{detail}</span>
                    </button>
                  );
                })}
              </div>
            </div>

            <div role="tabpanel" id="veil-panel" aria-labelledby={`veil-tab-${veilCase}`}>
              <div className={styles.stepper}>
                <button
                  type="button"
                  className={clsx(
                    styles.playToggleBtn,
                    playing && styles.playToggleBtnPlaying,
                  )}
                  onClick={() => {
                    veilStartedRef.current = true;
                    if (!playing && step === 4) {
                      setStep(0);
                      setPlaying(true);
                    } else {
                      setPlaying((p) => !p);
                    }
                  }}
                >
                  {playing ? t.pauseLabel : step === 4 ? t.replayLabel : t.playLabel}
                </button>
                <div className={styles.stepTrackWrap}>
                  <div
                    className={clsx("dot-bar", styles.stepRailTrack)}
                    aria-hidden="true"
                  >
                    <i
                      className={styles.stepRailFill}
                      style={{
                        clipPath: `inset(0 ${Math.round((1 - step / 4) * 100)}% 0 0)`,
                      }}
                    />
                  </div>
                  <ol className={styles.stepList}>
                    {[
                      t.tickLabels[0],
                      t.tickLabels[1],
                      ...activeVeil.ticks,
                      t.tickLabels[2],
                    ].map((label, idx) => {
                      const [time, ...name] = label.split(" · ");
                      const dotState =
                        step > idx
                          ? "done"
                          : step === idx
                            ? playing && step < 4
                              ? "live"
                              : step === 4
                                ? "done"
                                : "claimed"
                            : "open";
                      return (
                        <li key={idx} className={styles.stepItem}>
                          <button
                            type="button"
                            className={clsx(
                              styles.stepBtn,
                              step > idx && styles.stepPast,
                              step === idx && styles.stepCurrent,
                              step === idx && playing && styles.stepCurrentPlaying,
                            )}
                            aria-current={step === idx ? "step" : undefined}
                            onClick={() => {
                              veilStartedRef.current = true;
                              setPlaying(false);
                              setStep(idx);
                            }}
                          >
                            <span className={styles.stepDotWrap} aria-hidden="true">
                              <DotStatus state={dotState} size={15} />
                            </span>
                            <span className={styles.stepTime}>{time}</span>
                            <span className={styles.stepName}>{name.join(" · ")}</span>
                          </button>
                        </li>
                      );
                    })}
                  </ol>
                </div>
              </div>

              <div className={styles.chatStage}>
                {/* Left: live Circle chat stream */}
                <div className={styles.chatRoom}>
                  <div className={styles.chatFeed}>
                    {/* 00:00s Question from Leo */}
                    <div
                      key={`q-${veilCase}-${step === 0 ? "send" : "sent"}`}
                      className={clsx(
                        styles.chatRow,
                        step === 0 && styles.chatRowEnter,
                      )}
                    >
                      <span className={styles.chatAvatar} aria-hidden="true">
                        L
                      </span>
                      <div className={styles.chatBody}>
                        <div className={styles.chatMeta}>
                          <span className={styles.chatSender}>
                            leo<span className={styles.chatDevice}>@lab-server</span>
                          </span>
                          <span className={styles.chatTime}>00:00s</span>
                        </div>
                        <div className={styles.chatBubble}>{t.initialQText}</div>
                      </div>
                    </div>

                    {/* 00:04s Teammate reply OR quiet-room divider */}
                    {step >= 2 &&
                      (veilCase === "post" ? (
                        <div
                          key={`quiet-${veilCase}`}
                          className={clsx(
                            styles.chatDividerPill,
                            step === 2 && styles.chatRowEnter,
                          )}
                        >
                          <span>{activeVeil.interruptionText}</span>
                        </div>
                      ) : (
                        <div
                          key={`p-${veilCase}-${step === 2 ? "send" : "sent"}`}
                          className={clsx(
                            styles.chatRow,
                            step === 2 && styles.chatRowEnter,
                          )}
                        >
                          <span className={styles.chatAvatar} aria-hidden="true">
                            {activeVeil.interruptionWho[0].toUpperCase()}
                          </span>
                          <div className={styles.chatBody}>
                            <div className={styles.chatMeta}>
                              <span className={styles.chatSender}>
                                {activeVeil.interruptionWho}
                                <span className={styles.chatDevice}>
                                  @{activeVeil.interruptionHandle.split("@")[1]}
                                </span>
                              </span>
                              <span className={styles.chatTime}>
                                {activeVeil.interruptionTime}
                              </span>
                            </div>
                            <div className={styles.chatBubble}>
                              {activeVeil.interruptionText}
                            </div>
                          </div>
                        </div>
                      ))}

                    {/* 00:08s Agent reply crossing from the Veil OR quiet withdrawal notice */}
                    {step >= 4 &&
                      (activeVeil.chatOutcomeWho ? (
                        <div
                          key={`agent-${veilCase}`}
                          className={clsx(styles.chatRow, styles.chatRowFromVeil)}
                        >
                          <span className={styles.chatAgentAvatar} aria-hidden="true">
                            <AgentMark handle="@suzent" size={24} className={styles.chatAgentSvg} />
                          </span>
                          <div className={styles.chatBody}>
                            <div className={styles.chatMeta}>
                              <span className={styles.chatSender}>
                                <span className={styles.chatDevice}>suzy@home-mini › </span>
                                suzent
                              </span>
                              <span className={styles.chatTime}>00:08s</span>
                            </div>
                            <div className={clsx(styles.chatBubble, styles.chatBubbleAgent)}>
                              {activeVeil.chatOutcomeText}
                            </div>
                            <div className={styles.chatTrace}>
                              <span aria-hidden="true">└─</span>
                              {activeVeil.chatTrace}
                            </div>
                          </div>
                        </div>
                      ) : (
                        <div
                          key={`drop-${veilCase}`}
                          className={clsx(styles.chatQuietReceipt, styles.chatRowEnter)}
                        >
                          <span className={styles.chatQuietCheck} aria-hidden="true">
                            ✓
                          </span>
                          <span>{activeVeil.chatOutcomeText}</span>
                        </div>
                      ))}
                  </div>

                  {/* Subtle live chatroom presence bar with frontend Braille spinner */}
                  <div className={styles.chatPresence} aria-live="polite">
                    {step < 4 ? (
                      <AsciiReel
                        frames={ASCII_BRAILLE_SPINNER}
                        mode="loop"
                        className={styles.asciiAccent}
                      />
                    ) : (
                      <DotStatus state="done" size={13} />
                    )}
                    <span>{chatPresenceText}</span>
                  </div>
                </div>

                {/* Center: crisp hairline Veil seam with single live state node */}
                <div
                  className={clsx(
                    styles.veilSeam,
                    step === 1 && styles.veilSeamActive,
                    (veilIsHolding || (step === 3 && veilCase === "post")) &&
                      styles.veilSeamActive,
                    step === 4 && activeVeil.chatOutcomeWho && styles.veilSeamOpen,
                    step === 4 && !activeVeil.chatOutcomeWho && styles.veilSeamShut,
                  )}
                  aria-hidden="true"
                >
                  {step === 4 && activeVeil.chatOutcomeWho && (
                    <span key={`beam-${veilCase}`} className={styles.veilBeam} />
                  )}
                  <span className={styles.veilSeamNode}>{veilSeamSymbol}</span>
                </div>

                {/* Right: @suzent's private Veil Drawer */}
                <div
                  className={clsx(
                    styles.veilDrawer,
                    step === 1 && playing && styles.veilDrawerScanning,
                  )}
                >
                  <div className={styles.veilDrawerHead}>
                    <span className={styles.veilDrawerAgent}>
                      <AgentMark handle="@suzent" size={16} className={styles.veilAgentLogo} />
                      <span>{t.veilOwner}</span>
                    </span>
                    <span className={styles.veilBadge}>{t.veilBadge}</span>
                  </div>

                  {/* Single evolving draft sheet */}
                  <div
                    key={`sheet-${veilCase}-${step === 4 ? "done" : "live"}`}
                    className={clsx(
                      styles.draftSheet,
                      step >= 1 && styles.draftSheetLive,
                      step === 4 && activeVeil.chatOutcomeWho && styles.draftSheetSent,
                      step === 4 && !activeVeil.chatOutcomeWho && styles.draftSheetDropped,
                    )}
                  >
                    <div className={styles.draftHead}>
                      <span
                        className={clsx(
                          styles.statePill,
                          (step === 1 || step === 4) && styles.statePillOn,
                        )}
                      >
                        {sheetBadge}
                      </span>
                      <span className={styles.chatTime}>{sheetTime}</span>
                    </div>

                    {step === 0 && (
                      <p className={styles.draftListening}>{t.listeningText}</p>
                    )}

                    {step === 1 && (
                      <p className={styles.draftText}>
                        {t.initialDraftText.slice(0, typedChars)}
                        {playing && (
                          <span className={styles.typingCursor} aria-hidden="true">
                            ▋
                          </span>
                        )}
                      </p>
                    )}

                    {(step === 2 || step === 3) && (
                      <p
                        className={clsx(
                          styles.draftText,
                          veilIsHolding && styles.draftTextHeld,
                        )}
                      >
                        {t.initialDraftText}
                      </p>
                    )}

                    {step === 4 && (
                      <>
                        {activeVeil.strikeDraft && (
                          <p className={styles.draftStrike}>{activeVeil.strikeDraft}</p>
                        )}
                        <p className={styles.draftText}>{activeVeil.finalDraft}</p>
                      </>
                    )}

                    {step === 4 && (
                      <div
                        className={clsx(
                          styles.sheetFooter,
                          activeVeil.chatOutcomeWho
                            ? styles.sheetFooterSent
                            : styles.sheetFooterDrop,
                        )}
                      >
                        {activeVeil.sheetFooter}
                      </div>
                    )}
                  </div>

                  {/* Compact Scry & Veil decision log with ASCII tree connectors */}
                  <ul className={styles.veilFeed} aria-live="polite">
                    {step >= 1 && (
                      <li
                        className={clsx(
                          styles.veilFeedItem,
                          step === 1 && styles.veilFeedCurrent,
                        )}
                      >
                        <span className={styles.veilFeedTree} aria-hidden="true">
                          {step === 1 ? "└─" : "├─"}
                        </span>
                        <span className={styles.veilFeedTime}>01s</span>
                        <span>{t.draftStartedLog}</span>
                      </li>
                    )}
                    {step >= 2 && (
                      <li
                        className={clsx(
                          styles.veilFeedItem,
                          step === 2 && styles.veilFeedCurrent,
                        )}
                      >
                        <span className={styles.veilFeedTree} aria-hidden="true">
                          {step === 2 ? "└─" : "├─"}
                        </span>
                        <span className={styles.veilFeedTime}>04s</span>
                        <span>{activeVeil.observedLine}</span>
                      </li>
                    )}
                    {step >= 3 && (
                      <li
                        className={clsx(
                          styles.veilFeedItem,
                          step === 3 && styles.veilFeedCurrent,
                        )}
                      >
                        <span className={styles.veilFeedTree} aria-hidden="true">
                          {step === 3 ? "└─" : "├─"}
                        </span>
                        <span className={styles.veilFeedTime}>06s</span>
                        <span>{activeVeil.holdReason}</span>
                      </li>
                    )}
                    {step >= 4 && (
                      <li
                        className={clsx(
                          styles.veilFeedItem,
                          styles.veilFeedCurrent,
                        )}
                      >
                        <span className={styles.veilFeedTree} aria-hidden="true">
                          └─
                        </span>
                        <span className={styles.veilFeedTime}>08s</span>
                        <span>{activeVeil.presenceDone}</span>
                      </li>
                    )}
                  </ul>
                </div>
              </div>
            </div>
          </div>
        </div>
      </section>

      {/* ── 03. SECURITY & LOCAL CONTROL ─────────────────────────────── */}
      <section className={styles.section} id="trust">
        <div className={styles.container}>
          <div className={styles.sectionHeader}>
            <div>
              <div className={styles.sectionEyebrow}>{t.trustEyebrow}</div>
              <h2 className={styles.sectionTitle}>{t.trustTitle}</h2>
              <p className={styles.sectionLead}>{t.trustLead}</p>
            </div>
            <Link
              href={localePath("/docs/concepts/security", locale)}
              className={styles.sectionLink}
            >
              {t.trustSecurityLink}
            </Link>
          </div>

          <div className={styles.trustSplit}>
            <figure className={styles.trustPlate}>
              <div className={styles.trustPlateMedia}>
                <img
                  src="/img/landing/sanctuary.webp"
                  alt=""
                  className={styles.artworkImg}
                  loading="lazy"
                  decoding="async"
                />
              </div>
              <figcaption className={styles.trustPlateCaption}>
                <span>{t.trustPlateCaption}</span>
              </figcaption>
            </figure>

            <ol className={styles.trustList}>
              {t.trustItems.map((item, idx) => (
                <li key={item.tag} className={styles.trustRow}>
                  <div className={styles.trustRowMeta}>
                    <span className={styles.trustNum}>0{idx + 1}</span>
                    <span className={styles.trustTag}>{item.tag}</span>
                  </div>
                  <h3 className={styles.trustTitle}>{item.title}</h3>
                  <p className={styles.trustDesc}>{item.desc}</p>
                </li>
              ))}
            </ol>
          </div>
        </div>
      </section>

      {/* ── CLOSING CTA ──────────────────────────────────────────────── */}
      <section className={styles.closing}>
        <AsciiFieldCanvas variant="closing" className={styles.asciiBackdrop} />
        <div className={styles.container}>
          <div className={styles.closingInner}>
            <CircleHalftoneEmblem
              circleId="research-lab"
              members={[true, true, true, true, true]}
              running
              className={styles.closingEmblem}
            />
            <h2 className={styles.closingTitle}>{t.closingTitle}</h2>
            <p className={styles.closingLead}>{t.closingLead}</p>
            <div className={styles.quickStrip}>
              {t.quickItems.map((q) => (
                <div key={q.cmd} className={styles.quickItem}>
                  <code>{q.cmd}</code>
                  <span className={styles.quickLabel}>{q.label}</span>
                </div>
              ))}
            </div>
            <div className={styles.closingActions}>
              <HalftoneLink
                href={localePath("/docs/guide/getting-started", locale)}
                className={styles.primaryCta}
              >
                {t.ctaStart} →
              </HalftoneLink>
              <a
                href="https://github.com/suzent/enoxian"
                target="_blank"
                rel="noopener noreferrer"
                className={styles.secondaryCta}
              >
                GitHub ↗
              </a>
            </div>
          </div>
        </div>
      </section>
    </div>
  );
}
