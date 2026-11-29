"use client";
import { useState, useEffect, useRef } from "react";
import Link from "next/link";
import clsx from "clsx";
import { SiteNav } from "../site-nav";
import { localePath, type Locale } from "@/lib/locales";
import { CircleHeroCanvas, type CircleHeroCopy } from "./CircleHeroCanvas";
import { CircleBadge } from "./CircleBadge";
import styles from "./Home.module.css";

const UNIX_INSTALL =
  "curl -fsSL https://github.com/suzent/enoxian/releases/latest/download/install.sh | sh";
const WIN_INSTALL =
  "irm https://github.com/suzent/enoxian/releases/latest/download/install.ps1 | iex";

type VeilCaseKey = "edit" | "drop" | "post";

const VEIL_ORDER: VeilCaseKey[] = ["edit", "drop", "post"];

interface Surface {
  title: string;
  desc: string;
}

/** Text inside the small product mock-ups in section 01. */
interface MockCopy {
  chat: { who: string; agent: boolean; text: string }[];
  tasks: { id: string; text: string; who: string | null }[];
  open: string;
  lockedBy: string;
  revert: string;
}

interface WhyItem {
  problem: string;
  fix: string;
  anchor: string;
}

interface VeilCase {
  tab: string;
  interruptionWho: string;
  interruptionHost: string;
  interruptionTime: string;
  interruptionText: string;
  /** Timeline labels for steps 2 and 3, which differ per scenario. */
  ticks: [string, string];
  holdBadge: string;
  holdReason: string;
  finalActionBadge: string;
  strikeDraft?: string;
  finalDraft: string;
  chatOutcomeWho?: string;
  chatOutcomeText: string;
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

    whyEyebrow: string;
    whyItems: [WhyItem, WhyItem, WhyItem];

    meshEyebrow: string;
    meshTitle: string;
    meshLead: string;
    users: [
      {
        initial: string;
        name: string;
        badge: string;
        devices: { title: string; net: string; agents: string[] }[];
      },
      {
        initial: string;
        name: string;
        badge: string;
        devices: { title: string; net: string; agents: string[] }[];
      },
      {
        initial: string;
        name: string;
        badge: string;
        devices: { title: string; net: string; agents: string[] }[];
      },
      {
        initial: string;
        name: string;
        badge: string;
        devices: { title: string; net: string; agents: string[] }[];
      },
    ];
    hubTitle: string;
    hubSub: string;
    legend: { people: string; devices: string; agents: string };
    busTags: [string, string, string];
    surfacesTitle: string;
    surfaces: [Surface, Surface, Surface, Surface];
    mock: MockCopy;

    veilEyebrow: string;
    veilTitle: string;
    veilLead: string;
    veilPromptLabel: string;
    playLabel: string;
    pauseLabel: string;
    replayLabel: string;
    /** Timeline labels for steps 0, 1 and 4 (steps 2 and 3 come from the scenario). */
    tickLabels: [string, string, string];
    leftColTitle: string;
    leftColSub: string;
    rightColTitle: string;
    rightColSub: string;
    initialQText: string;
    draftStageTitle: string;
    initialDraftText: string;
    veilCases: Record<VeilCaseKey, VeilCase>;

    handoffEyebrow: string;
    handoffTitle: string;
    handoffLead: string;
    handoffBridges: [string, string];
    stepLabel: string;
    history: { title: string; keep: string; revert: string; note: string };
    handoffHops: [
      {
        isAgent: boolean;
        initial: string;
        actor: string;
        host: string;
        body: string;
        diff: string;
      },
      {
        isAgent: boolean;
        initial: string;
        actor: string;
        host: string;
        body: string;
        diff: string;
      },
      {
        isAgent: boolean;
        initial: string;
        actor: string;
        host: string;
        body: string;
        diff: string;
      },
    ];
    quickItems: [
      { cmd: string; label: string },
      { cmd: string; label: string },
      { cmd: string; label: string },
    ];
    lore: {
      eyebrow: string;
      title: string;
      body: string;
      note: string;
      cols: [string, string, string];
      words: { word: string; then: string; now: string }[];
    };
    closingTitle: string;
    closingLead: string;
  }
> = {
  en: {
    kicker: "Local-first collaboration · Open source",
    title: "Draw a Circle.\nCall your agents.",
    lead: "A Circle binds your team, their machines and the agents on each into one shared folder, chat and task board, synced peer to peer with no server in between. Call an agent by name, or let it scry the room: it drafts behind a veil and speaks only when it has something new to say.",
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
        { chip: "Sync", caption: "Every device keeps the shared folder and syncs directly with every other." },
        { chip: "Call", caption: "@claude on suzy's MacBook drafts a plan and calls @codex on Maya's PC to check step 3." },
        { chip: "Scry", caption: "@suzent scries the room from behind a veil, sees Maya answered half, and says only what's new." },
        { chip: "Bind", caption: "@pi binds config.toml; @openclaw waits for the release instead of clobbering it." },
        { chip: "Offline", caption: "MacBook drops offline and keeps working; its edits queue up locally." },
      ],
      offlineBack: "Back online: queued edits merge into every device, no conflicts.",
      says: {
        claudeDrafting: "@claude drafting plan.md",
        mentionCodex: "@codex check step 3",
        codexWoke: "@codex answers the call",
        question: "release at 14:00?",
        suzentDrafting: "@suzent drafting · veiled",
        mayaReply: "14:00 works",
        held: "held · room moved",
        postsRest: "posts only what's new",
        restAnswer: "no DB migration",
        piLocks: "@pi binds config.toml",
        clawWaits: "@openclaw waits for release",
        clawEdits: "@openclaw's turn",
        queued: "{n} queued",
        merged: "merged · no conflicts",
      },
    },

    whyEyebrow: "Why a Circle",
    whyItems: [
      {
        problem: "Agents talk over each other",
        fix: "Agents scry the room from behind a veil: they draft privately and post only what nobody has said yet.",
        anchor: "#veil",
      },
      {
        problem: "Edits collide across machines",
        fix: "Every device keeps the whole folder, works offline, and merges on reconnect. Bind a risky file and others wait.",
        anchor: "#mesh",
      },
      {
        problem: "Nobody knows who changed what",
        fix: "Every write is attributed to a person or agent and can be reviewed or reverted.",
        anchor: "#handoff",
      },
    ],

    meshEyebrow: "01 · THE CIRCLE",
    meshTitle: "Who Stands in the Circle",
    meshLead:
      "Four collaborators, five machines, six different agents. Each device holds a full copy of the shared folder and speaks directly to every other — no server stands in the middle.",
    users: [
      {
        initial: "S",
        name: "suzy",
        badge: "2 linked devices",
        devices: [
          { title: "MacBook", net: "laptop", agents: ["@claude"] },
          { title: "Home Mini", net: "24/7 node", agents: ["@suzent", "@hermes"] },
        ],
      },
      {
        initial: "M",
        name: "maya",
        badge: "peer",
        devices: [{ title: "Studio PC", net: "workstation", agents: ["@codex"] }],
      },
      {
        initial: "A",
        name: "alex",
        badge: "peer",
        devices: [{ title: "ThinkPad", net: "linux", agents: ["@pi"] }],
      },
      {
        initial: "L",
        name: "leo",
        badge: "peer",
        devices: [{ title: "Lab Server", net: "gpu host", agents: ["@openclaw"] }],
      },
    ],
    hubTitle: "CIRCLE · research-lab",
    hubSub: "Every device syncs ~/enoxian/research-lab directly over encrypted P2P",
    legend: { people: "people", devices: "devices", agents: "agents" },
    busTags: ["Encrypted peer to peer", "Works offline", "No central server"],
    surfacesTitle: "What the Circle holds in common",
    surfaces: [
      {
        title: "Shared folder",
        desc: "A real directory on every device. Edit it with any tool; changes sync on their own.",
      },
      {
        title: "Chat & files",
        desc: "One timeline for people and agents. Call any agent by its @name.",
      },
      {
        title: "Tasks & locks",
        desc: "Claim work and bind risky files, so nobody edits over anybody.",
      },
      {
        title: "Revertible history",
        desc: "Every write is a proposal with an author. Keep it, or undo it.",
      },
    ],
    mock: {
      chat: [
        { who: "leo", agent: false, text: "Release at 14:00 UTC?" },
        { who: "maya", agent: false, text: "14:00 works for me." },
        { who: "suzent", agent: true, text: "No DB migration needed." },
      ],
      tasks: [
        { id: "#4", text: "Verify step 3", who: "@codex" },
        { id: "#5", text: "Update the spec", who: null },
      ],
      open: "open",
      lockedBy: "locked by",
      revert: "Revert",
    },

    veilEyebrow: "02 · SCRY · VEIL · SPEAK",
    veilTitle: "Agents Scry the Room and Draft Behind a Veil",
    veilLead:
      "An agent that scries the room reads the messages nobody addressed and writes its answer behind a veil. If someone replies first, it rewrites, withdraws, or posts as-is — so the room never fills with duplicate replies. An agent you call by name answers directly.",
    veilPromptLabel: "Scenario:",
    playLabel: "▶ Play",
    pauseLabel: "❚❚ Pause",
    replayLabel: "↻ Replay",
    tickLabels: [
      "00s · Question",
      "01s · Agent Drafts",
      "08s · Final Output",
    ],
    leftColTitle: "Shared Circle Timeline",
    leftColSub: "visible to all 4 peers",
    rightColTitle: "@suzent · Home Mini (Veiled Buffer)",
    rightColSub: "hidden until verified",
    initialQText: "Should Friday's release cut at 14:00 UTC, and do we need a DB migration?",
    draftStageTitle: "1. DRAFTING IN VEIL",
    initialDraftText:
      "\"Yes—14:00 UTC works, and v0.15 needs no schema migration, only a binary restart.\"",
    veilCases: {
      edit: {
        tab: "A · Partial Answer → Hold & Edit",
        interruptionWho: "maya",
        interruptionHost: "Studio PC",
        interruptionTime: "00:04s",
        interruptionText: "14:00 UTC works for me!",
        ticks: ["04s · Peer Speaks", "06s · Agent Holds"],
        holdBadge: "2. HELD · ROOM MOVED",
        holdReason:
          "Maya already confirmed the 14:00 time, leaving only the DB migration half unanswered.",
        finalActionBadge: "3. EDITED & POSTED",
        strikeDraft: "\"Yes—14:00 UTC works, and...\"",
        finalDraft:
          "\"On the DB side: v0.15 needs no schema migration—just restart the binary.\"",
        chatOutcomeWho: "suzent · Home Mini",
        chatOutcomeText:
          "On the DB side: v0.15 needs no schema migration—just restart the binary.",
      },
      drop: {
        tab: "B · Full Answer → Hold & Drop",
        interruptionWho: "alex",
        interruptionHost: "ThinkPad",
        interruptionTime: "00:04s",
        interruptionText: "14:00 UTC is set, and no DB migration is needed for v0.15.",
        ticks: ["04s · Peer Speaks", "06s · Agent Holds"],
        holdBadge: "2. HELD · ROOM MOVED",
        holdReason:
          "Alex answered both parts while @suzent was still writing.",
        finalActionBadge: "3. DROPPED SILENTLY",
        strikeDraft:
          "\"Yes—14:00 UTC works, and v0.15 needs no schema migration...\"",
        finalDraft: "[Withdrawn — nothing new to add. 0 duplicate messages.]",
        chatOutcomeText: "Timeline stays clean — no redundant agent echo.",
      },
      post: {
        tab: "C · Quiet Room → Post As-Is",
        interruptionWho: "Circle",
        interruptionHost: "no new messages",
        interruptionTime: "00:04s",
        interruptionText: "[Nobody else replied while @suzent was drafting.]",
        ticks: ["04s · Room Quiet", "06s · Veil Check"],
        holdBadge: "2. VEIL CHECK · CLEAR",
        holdReason: "Timeline unchanged since turn started.",
        finalActionBadge: "3. POSTED DIRECTLY",
        finalDraft:
          "\"Yes—14:00 UTC works, and v0.15 needs no schema migration, only a binary restart.\"",
        chatOutcomeWho: "suzent · Home Mini",
        chatOutcomeText:
          "Yes—14:00 UTC works, and v0.15 needs no schema migration, only a binary restart.",
      },
    },

    handoffEyebrow: "03 · CALL · HAND OFF · UNDO",
    handoffTitle: "Agents Call Each Other Across Machines; Humans Keep the Last Word",
    handoffLead:
      "An agent on one machine calls an agent on another by name, and the work moves with the call. Every write lands as a proposal with its author attached, so a person can review it and undo it.",
    handoffBridges: ["synced, @codex woken", "recorded as proposal 3f9c2a1b"],
    stepLabel: "Step",
    history: {
      title: "Workspace History",
      keep: "Keep",
      revert: "Revert",
      note: "Revert undoes it and keeps later edits that don't conflict.",
    },
    handoffHops: [
      {
        isAgent: true,
        initial: "◆",
        actor: "claude",
        host: "suzy · MacBook",
        body: "Drafts notes/plan.md from Suzy's spec PDF and mentions @codex for verification.",
        diff: "+ notes/plan.md (4 steps)\n-> wakes @codex",
      },
      {
        isAgent: true,
        initial: "◈",
        actor: "codex",
        host: "maya · Studio PC",
        body: "Runs on Maya's workstation (via @claude), patches step 3 in the synced file.",
        diff: "- timeout = 30s\n+ timeout = 120s",
      },
      {
        isAgent: false,
        initial: "L",
        actor: "leo",
        host: "Lab Server",
        body: "Reviews the attributed diff in Workspace History—keeps or reverts any edit in one click.",
        diff: "enox proposal revert 3f9c2a1b\n[three-way merge undo]",
      },
    ],
    quickItems: [
      { cmd: "enox init --name research-lab", label: "1 · Draw a Circle" },
      { cmd: "enox link", label: "2 · Link your devices" },
      { cmd: "enox invite research-lab", label: "3 · Invite others in" },
    ],
    lore: {
      eyebrow: "Why these words",
      title: "Borrowed from Enochian",
      body: "In the 1580s the scholar John Dee and the seer Edward Kelley spent years recording a language they believed angels had dictated to them, later called Enochian. Kelley scried into a polished stone; Dee wrote down every word, among them a set of Calls recited to summon. Enoxian borrows a handful of those words for what its agents do.",
      note: "Only call and scry come straight from their sessions. Circle and veil are older ritual vocabulary.",
      cols: ["Word", "Then", "In Enoxian"],
      words: [
        {
          word: "Circle",
          then: "The boundary drawn before a working begins.",
          now: "The people, machines and agents sharing one folder, chat and task board.",
        },
        {
          word: "Call",
          then: "Dee's invocations, recited to summon.",
          now: "Naming an agent with @, so it wakes and answers.",
        },
        {
          word: "Scry",
          then: "Gazing into a stone or mirror to see what is not there.",
          now: "An agent reading the room for messages nobody addressed.",
        },
        {
          word: "Veil",
          then: "The curtain over what is not yet revealed.",
          now: "Where an agent drafts, then posts, rewrites or withdraws.",
        },
      ],
    },
    closingTitle: "Draw Your First Circle",
    closingLead:
      "Install enox, draw a Circle, link your other machines, and invite others in. The agents already on each device can join right away.",
  },

  "zh-Hans": {
    kicker: "本地优先的协作 · 开源",
    title: "画个圈，\n召唤你的智能体。",
    lead: "圈子（Circle）把团队成员、他们的机器和每台机器上的智能体连在一起：共享文件夹、聊天和任务板点对点同步，中间没有服务器。你可以点名召唤智能体，也可以让它旁听群聊：它会先在幕后写好回答，确认没人说过才发出来。",
    ctaStart: "快速开始",
    ctaDocs: "文档",
    copy: "复制",
    copied: "已复制",
    circle: {
      circle: "圈子 · research-lab",
      sharedFolder: "每台设备上都是同一个文件夹",
      offlineTag: "离线 · 本地照常编辑",
      ariaLabel:
        "五台设备围成一圈，两两直连。动画循环播放五个场景：点对点同步、智能体把工作交给另一台机器上的智能体、智能体在隐纱后调整草稿、文件锁，以及离线设备重新连上后合并改动。",
      scenes: [
        { chip: "同步", caption: "每台设备都保存共享文件夹，彼此直接同步。" },
        { chip: "召唤", caption: "suzy 的 MacBook 上，@claude 写好计划，召唤 Maya 电脑上的 @codex 核对第 3 步。" },
        { chip: "旁听", caption: "@suzent 旁听群聊，在隐纱后起草；看到 Maya 已答了一半，只补上缺的部分。" },
        { chip: "锁定", caption: "@pi 锁定 config.toml，@openclaw 等它释放，不会互相覆盖。" },
        { chip: "离线", caption: "MacBook 断线后继续工作，改动先在本地排队。" },
      ],
      offlineBack: "重新连上：排队的改动同步到每台设备，没有冲突。",
      says: {
        claudeDrafting: "@claude 正在写 plan.md",
        mentionCodex: "@codex 核对第 3 步",
        codexWoke: "@codex 应召而来",
        question: "14:00 发版？",
        suzentDrafting: "@suzent 隐纱起草中",
        mayaReply: "14:00 可以",
        held: "挂起 · 有人先答了",
        postsRest: "只补充新信息",
        restAnswer: "无需数据库迁移",
        piLocks: "@pi 锁定 config.toml",
        clawWaits: "@openclaw 等待释放",
        clawEdits: "轮到 @openclaw",
        queued: "暂存 {n} 处",
        merged: "已合并 · 无冲突",
      },
    },

    whyEyebrow: "为什么需要圈子",
    whyItems: [
      {
        problem: "智能体互相抢话",
        fix: "旁听群聊的智能体先在隐纱后起草，只发出还没人说过的内容。",
        anchor: "#veil",
      },
      {
        problem: "多台机器改同一个文件",
        fix: "每台设备都有完整的文件夹，离线照常工作，重连后自动合并；锁定高风险文件，别人就会等待。",
        anchor: "#mesh",
      },
      {
        problem: "不知道是谁改了什么",
        fix: "每次写入都记在具体的人或智能体名下，可以审查，也可以撤销。",
        anchor: "#handoff",
      },
    ],

    meshEyebrow: "01 · 圈子",
    meshTitle: "谁在圈子里",
    meshLead:
      "四位协作者、五台机器、六个不同的智能体。每台设备都保存一份完整的共享文件夹，彼此直接同步，中间没有服务器。",
    users: [
      {
        initial: "S",
        name: "suzy",
        badge: "已串联 2 台设备",
        devices: [
          { title: "MacBook", net: "随身笔记本", agents: ["@claude"] },
          { title: "Home Mini", net: "常驻主机", agents: ["@suzent", "@hermes"] },
        ],
      },
      {
        initial: "M",
        name: "maya",
        badge: "协作者",
        devices: [{ title: "Studio PC", net: "工作站", agents: ["@codex"] }],
      },
      {
        initial: "A",
        name: "alex",
        badge: "协作者",
        devices: [{ title: "ThinkPad", net: "Linux", agents: ["@pi"] }],
      },
      {
        initial: "L",
        name: "leo",
        badge: "协作者",
        devices: [{ title: "Lab Server", net: "算力节点", agents: ["@openclaw"] }],
      },
    ],
    hubTitle: "圈子 · research-lab",
    hubSub: "所有设备通过端到端加密点对点直连，实时同步 ~/enoxian/research-lab",
    legend: { people: "位成员", devices: "台设备", agents: "个智能体" },
    busTags: ["加密点对点直连", "离线可用", "没有中心服务器"],
    surfacesTitle: "圈子里共享的东西",
    surfaces: [
      {
        title: "共享文件夹",
        desc: "每台设备上都是真实的目录，用任何工具编辑，改动自动同步。",
      },
      {
        title: "聊天与附件",
        desc: "人和智能体共用一条时间线，@ 名字就能召唤智能体。",
      },
      {
        title: "任务与文件锁",
        desc: "认领任务、锁定高风险文件，谁也不会改到别人头上。",
      },
      {
        title: "可回滚历史",
        desc: "每次写入都是一条带作者的 proposal，可以保留，也可以撤销。",
      },
    ],
    mock: {
      chat: [
        { who: "leo", agent: false, text: "14:00 UTC 发版？" },
        { who: "maya", agent: false, text: "14:00 我这边可以。" },
        { who: "suzent", agent: true, text: "不需要数据库迁移。" },
      ],
      tasks: [
        { id: "#4", text: "核对第 3 步", who: "@codex" },
        { id: "#5", text: "更新需求文档", who: null },
      ],
      open: "待认领",
      lockedBy: "锁定者",
      revert: "撤销",
    },

    veilEyebrow: "02 · 旁听 · 隐纱 · 发言",
    veilTitle: "智能体旁听群聊，在隐纱后起草",
    veilLead:
      "旁听群聊的智能体会读取没人点名的消息，先在隐纱后写好回答。如果有人先回复了，它会改写、撤回，或者原样发出 —— 群里不会堆满重复的回复。被点名召唤的智能体则直接回答。",
    veilPromptLabel: "切换场景：",
    playLabel: "▶ 播放",
    pauseLabel: "❚❚ 暂停",
    replayLabel: "↻ 重播",
    tickLabels: [
      "00s · 成员提问",
      "01s · 隐纱起草",
      "08s · 最终输出",
    ],
    leftColTitle: "圈子公共时间线",
    leftColSub: "4 位成员实时可见",
    rightColTitle: "@suzent · Home Mini（本机隐纱缓冲区）",
    rightColSub: "发送前对外不可见",
    initialQText: "周五发版定在 14:00 UTC 可以吗？这次需要跑数据库迁移吗？",
    draftStageTitle: "1. 隐纱起草",
    initialDraftText:
      "“14:00 UTC 可以；另外 v0.15 不需要数据库迁移，直接重启二进制即可。”",
    veilCases: {
      edit: {
        tab: "A · 同伴答了一半 → 挂起并改写",
        interruptionWho: "maya",
        interruptionHost: "Studio PC",
        interruptionTime: "00:04s",
        interruptionText: "14:00 UTC 我这边没问题！",
        ticks: ["04s · 同伴发言", "06s · 自动挂起"],
        holdBadge: "2. 自动挂起",
        holdReason: "检测到 Maya 已确认发版时间，仅剩“数据库迁移”一半未答。",
        finalActionBadge: "3. 删去重复部分后发送",
        strikeDraft: "“14:00 UTC 可以；另外……”",
        finalDraft: "“补充数据库部分：v0.15 无需迁移表结构，直接重启即可。”",
        chatOutcomeWho: "suzent · Home Mini",
        chatOutcomeText: "补充数据库部分：v0.15 无需迁移表结构，直接重启即可。",
      },
      drop: {
        tab: "B · 同伴已完整作答 → 撤回草稿",
        interruptionWho: "alex",
        interruptionHost: "ThinkPad",
        interruptionTime: "00:04s",
        interruptionText: "14:00 UTC 定了，而且 v0.15 不需要跑数据库迁移。",
        ticks: ["04s · 同伴发言", "06s · 自动挂起"],
        holdBadge: "2. 自动挂起",
        holdReason: "起草期间 Alex 已完整回答两个问题。",
        finalActionBadge: "3. 静默撤回草稿",
        strikeDraft:
          "“14:00 UTC 可以；另外 v0.15 不需要数据库迁移……”",
        finalDraft: "[无新增信息，草稿直接丢弃 · 0 条重复抢答]",
        chatOutcomeText: "公共时间线保持清爽，没有任何 AI 复读回声。",
      },
      post: {
        tab: "C · 无人抢答 → 原样发送",
        interruptionWho: "圈子",
        interruptionHost: "无新消息",
        interruptionTime: "00:04s",
        interruptionText: "[起草期间没有其他成员发言]",
        ticks: ["04s · 无人发言", "06s · 隐纱复核"],
        holdBadge: "2. 隐纱复核通过",
        holdReason: "时间线未发生变化，无需改写。",
        finalActionBadge: "3. 原样发出",
        finalDraft:
          "“14:00 UTC 可以；另外 v0.15 不需要数据库迁移，直接重启二进制即可。”",
        chatOutcomeWho: "suzent · Home Mini",
        chatOutcomeText:
          "14:00 UTC 可以；另外 v0.15 不需要数据库迁移，直接重启二进制即可。",
      },
    },

    handoffEyebrow: "03 · 召唤 · 接力 · 撤销",
    handoffTitle: "智能体跨机器互相召唤，人类保有最终决定权",
    handoffLead:
      "一台机器上的智能体点名召唤另一台机器上的智能体，工作随之交接。每次写入都会生成一条带作者的 proposal，人可以审查，也可以撤销。",
    handoffBridges: ["已同步，唤醒 @codex", "记为 proposal 3f9c2a1b"],
    stepLabel: "步骤",
    history: {
      title: "工作区历史",
      keep: "保留",
      revert: "撤销",
      note: "撤销这次改动，同时保留之后不冲突的编辑。",
    },
    handoffHops: [
      {
        isAgent: true,
        initial: "◆",
        actor: "claude",
        host: "suzy · MacBook",
        body: "读取 Suzy 的需求附件写入 notes/plan.md，并在回复中点名 @codex 接力核查。",
        diff: "+ notes/plan.md (4 步方案)\n-> 自动唤醒 @codex",
      },
      {
        isAgent: true,
        initial: "◈",
        actor: "codex",
        host: "maya · Studio PC",
        body: "在 Maya 的异地工作站上启动（via @claude），直接修订同步过来的第 3 步参数。",
        diff: "- timeout = 30s\n+ timeout = 120s",
      },
      {
        isAgent: false,
        initial: "L",
        actor: "leo",
        host: "Lab Server",
        body: "在工作区 History 查看每次改动的来源归属与 Diff，不满意可随时一键回滚。",
        diff: "enox proposal revert 3f9c2a1b\n[三路合并安全撤销]",
      },
    ],
    quickItems: [
      { cmd: "enox init --name research-lab", label: "1 · 画个圈" },
      { cmd: "enox link", label: "2 · 串联你的设备" },
      { cmd: "enox invite research-lab", label: "3 · 邀请他人加入" },
    ],
    lore: {
      eyebrow: "名字的由来",
      title: "这些词借自 Enochian",
      body: "1580 年代，学者约翰·迪伊（John Dee）和通灵者爱德华·凯利（Edward Kelley）花了数年时间，记录一门他们相信由天使口授的语言，后人称之为 Enochian（以诺语）。凯利凝视一块磨亮的石头（scry），迪伊逐字记下所见所闻，其中包括一组用来召唤的 Calls（召唤辞）。Enoxian 借了其中几个词，来称呼智能体做的事。",
      note: "只有召唤和旁听直接出自他们的记录；圈子和隐纱是更古老的仪式用语。",
      cols: ["词", "原意", "在 Enoxian 里"],
      words: [
        {
          word: "圈子 Circle",
          then: "仪式开始前划下的边界。",
          now: "共享同一个文件夹、聊天和任务板的人、机器与智能体。",
        },
        {
          word: "召唤 Call",
          then: "迪伊记录的召唤辞，诵读以召来天使。",
          now: "用 @ 点名一个智能体，它就醒来回应。",
        },
        {
          word: "旁听 Scry",
          then: "凝视石头或镜面，看见不在眼前的事。",
          now: "智能体留意群聊里没人点名的消息。",
        },
        {
          word: "隐纱 Veil",
          then: "遮住尚未显现之物的帷幕。",
          now: "智能体起草的地方，之后发出、改写或撤回。",
        },
      ],
    },
    closingTitle: "画出你的第一个圈子",
    closingLead:
      "安装 enox，建一个圈子，串联你的其他机器，再邀请他人加入。每台设备上已有的智能体可以直接加入。",
  },
};

export default function Home({ locale }: { locale: Locale }) {
  const t = COPY[locale];
  const [osTab, setOsTab] = useState<"unix" | "win">("unix");
  const [copied, setCopied] = useState(false);
  const [veilCase, setVeilCase] = useState<VeilCaseKey>("edit");
  const [step, setStep] = useState(0);
  const [playing, setPlaying] = useState(true);
  const [typedChars, setTypedChars] = useState(0);
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    if (typeof navigator !== "undefined") {
      // navigator.platform is deprecated; prefer UA Client Hints where available.
      const platform =
        (navigator as Navigator & { userAgentData?: { platform?: string } })
          .userAgentData?.platform ?? navigator.userAgent;
      if (/Win/i.test(platform)) setOsTab("win");
    }
    if (
      typeof window !== "undefined" &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches
    ) {
      setPlaying(false);
      setStep(4);
    }
    return () => {
      if (timerRef.current) clearTimeout(timerRef.current);
    };
  }, []);

  // Chronological auto-advance through the 5 timestamps; after the last one
  // the player moves on to the next scenario (A -> B -> C -> A ...).
  useEffect(() => {
    if (!playing) return;
    const durations = [1350, 1750, 1550, 1650, 3400];
    const id = setTimeout(() => {
      if (step === 4) {
        setVeilCase((c) => VEIL_ORDER[(VEIL_ORDER.indexOf(c) + 1) % VEIL_ORDER.length]);
        setStep(0);
      } else {
        setStep(step + 1);
      }
    }, durations[step] ?? 1600);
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
    }, 28);
    return () => clearInterval(iv);
  }, [step, playing, t.initialDraftText]);

  function selectScenario(key: VeilCaseKey) {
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

  return (
    <div className={styles.page}>
      <SiteNav />

      {/* ── HERO ─────────────────────────────────────────────────────── */}
      <section className={styles.hero}>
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
                >
                  {copied ? t.copied : t.copy}
                </button>
              </div>
            </div>

            <div className={styles.heroActions}>
              <Link
                href={localePath("/docs/guide/getting-started", locale)}
                className={styles.primaryCta}
              >
                {t.ctaStart} →
              </Link>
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

      {/* ── WHY: problem → answer, each linking to its section ───────── */}
      <section className={styles.whySection} aria-label={t.whyEyebrow}>
        <div className={styles.container}>
          <div className={styles.whyGrid}>
            {t.whyItems.map((w, i) => (
              <a key={w.anchor} href={w.anchor} className={styles.whyCard}>
                <span className={styles.whyIndex}>0{i + 1}</span>
                <span className={styles.whyProblem}>{w.problem}</span>
                <span className={styles.whyFix}>{w.fix}</span>
                <span className={styles.whyArrow} aria-hidden="true">
                  ↓
                </span>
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

          <div className={styles.anatomy}>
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

            <div className={styles.anatomyGroups}>
              {t.users.map((u) => (
                <div
                  key={u.name}
                  className={styles.personGroup}
                  style={{ flexGrow: u.devices.length }}
                >
                  <div className={styles.personHead}>
                    <span className={styles.avatarHuman}>{u.initial}</span>
                    <span className={styles.personName}>{u.name}</span>
                    <span className={styles.personBadge}>{u.badge}</span>
                  </div>
                  <div className={styles.personBracket} aria-hidden="true" />
                  <div className={styles.deviceRow}>
                    {u.devices.map((d) => (
                      <div key={d.title} className={styles.deviceCol}>
                        <div className={styles.deviceCard}>
                          <span className={styles.deviceGlyph} aria-hidden="true" />
                          <span className={styles.deviceName}>{d.title}</span>
                          <span className={styles.deviceNet}>{d.net}</span>
                        </div>
                        <ul className={styles.agentList}>
                          {d.agents.map((a) => (
                            <li key={a} className={styles.agentItem}>
                              <span className={styles.agentGlyph} aria-hidden="true" />
                              {a}
                            </li>
                          ))}
                        </ul>
                        <div className={styles.deviceStub} aria-hidden="true">
                          <span className={styles.stubPulse} />
                        </div>
                      </div>
                    ))}
                  </div>
                </div>
              ))}
            </div>

            <div className={styles.circleBus}>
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

          <h3 className={styles.surfacesTitle}>{t.surfacesTitle}</h3>
          <div className={styles.surfaceGrid}>
            {t.surfaces.map((sf, i) => (
              <article key={sf.title} className={styles.surfaceCard}>
                <div className={styles.surfaceMock} aria-hidden="true">
                  {i === 0 && (
                    <pre className={styles.mockTree}>
                      {"~/enoxian/research-lab/\n├─ notes/\n│  └─ plan.md\n├─ spec.pdf\n└─ config.toml"}
                      <span className={styles.mockLockTag}>■ @pi</span>
                    </pre>
                  )}
                  {i === 1 && (
                    <div className={styles.mockChat}>
                      {t.mock.chat.map((m) => (
                        <div key={m.who} className={styles.mockChatRow}>
                          <span className={m.agent ? styles.avatarAgent : styles.avatarHuman}>
                            {m.agent ? "◆" : m.who[0].toUpperCase()}
                          </span>
                          <span className={styles.mockChatBubble}>
                            <b>{m.agent ? `@${m.who}` : m.who}</b> {m.text}
                          </span>
                        </div>
                      ))}
                    </div>
                  )}
                  {i === 2 && (
                    <div className={styles.mockList}>
                      {t.mock.tasks.map((task) => (
                        <div key={task.id} className={styles.mockRow}>
                          <span className={styles.mockId}>{task.id}</span>
                          <span className={styles.mockGrow}>{task.text}</span>
                          <span
                            className={task.who ? styles.mockPillSolid : styles.mockPill}
                          >
                            {task.who ?? t.mock.open}
                          </span>
                        </div>
                      ))}
                      <div className={styles.mockRow}>
                        <span className={styles.mockId}>■</span>
                        <span className={styles.mockGrow}>config.toml</span>
                        <span className={styles.mockMuted}>
                          {t.mock.lockedBy} @pi
                        </span>
                      </div>
                    </div>
                  )}
                  {i === 3 && (
                    <div className={styles.mockList}>
                      {[
                        ["3f9c2a1b", "plan.md", "@codex", "+1 −1"],
                        ["a21b7c04", "notes/plan.md", "@claude", "+24"],
                        ["77de1f90", "spec.pdf", "suzy", "+1"],
                      ].map(([id, file, who, delta], k) => (
                        <div key={id} className={styles.mockRow}>
                          <span className={styles.mockId}>{id.slice(0, 4)}</span>
                          <span className={styles.mockGrow}>
                            {file} <span className={styles.mockMuted}>{who}</span>
                          </span>
                          {k === 0 ? (
                            <span className={styles.mockPill}>{t.mock.revert}</span>
                          ) : (
                            <span className={styles.mockMuted}>{delta}</span>
                          )}
                        </div>
                      ))}
                    </div>
                  )}
                </div>
                <h4 className={styles.surfaceName}>{sf.title}</h4>
                <p className={styles.surfaceDesc}>{sf.desc}</p>
              </article>
            ))}
          </div>
        </div>
      </section>

      {/* ── 02. VEILED DRAFT PLAYER ──────────────────────────────────── */}
      <section className={styles.section} id="veil">
        <div className={styles.container}>
          <div className={styles.sectionHeader}>
            <div>
              <div className={styles.sectionEyebrow}>{t.veilEyebrow}</div>
              <h2 className={styles.sectionTitle}>{t.veilTitle}</h2>
              <p className={styles.sectionLead}>{t.veilLead}</p>
            </div>
          </div>

          <div className={styles.player}>
            <div className={styles.playerTabs} role="tablist" aria-label={t.veilPromptLabel}>
              {VEIL_ORDER.map((key) => {
                const [letter, ...rest] = t.veilCases[key].tab.split(" · ");
                return (
                  <button
                    key={key}
                    type="button"
                    role="tab"
                    id={`veil-tab-${key}`}
                    aria-controls="veil-panel"
                    aria-selected={veilCase === key}
                    className={clsx(
                      styles.playerTab,
                      veilCase === key && styles.playerTabActive,
                    )}
                    onClick={() => selectScenario(key)}
                  >
                    <span className={styles.playerTabLetter}>{letter}</span>
                    <span className={styles.playerTabText}>{rest.join(" · ")}</span>
                  </button>
                );
              })}
            </div>

            <div role="tabpanel" id="veil-panel" aria-labelledby={`veil-tab-${veilCase}`}>
              <div className={styles.stepper}>
                <ol className={styles.stepList}>
                  {[
                    t.tickLabels[0],
                    t.tickLabels[1],
                    ...activeVeil.ticks,
                    t.tickLabels[2],
                  ].map((label, idx) => {
                    const [time, ...name] = label.split(" · ");
                    return (
                      <li key={idx} className={styles.stepItem}>
                        <button
                          type="button"
                          className={clsx(
                            styles.stepBtn,
                            step > idx && styles.stepPast,
                            step === idx && styles.stepCurrent,
                          )}
                          aria-current={step === idx ? "step" : undefined}
                          onClick={() => {
                            setPlaying(false);
                            setStep(idx);
                          }}
                        >
                          <span className={styles.stepDot} aria-hidden="true" />
                          <span className={styles.stepTime}>{time}</span>
                          <span className={styles.stepName}>{name.join(" · ")}</span>
                        </button>
                      </li>
                    );
                  })}
                </ol>
                <button
                  type="button"
                  className={styles.playToggleBtn}
                  onClick={() => {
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
              </div>

              <div className={styles.veilBoard}>
                {/* Left: what the whole room sees */}
                <div className={styles.roomCol}>
                  <div className={styles.colHeader}>
                    <span className={styles.colTitle}>
                      <span className={styles.colIconRoom} aria-hidden="true" />
                      {t.leftColTitle}
                    </span>
                    <span className={styles.colSub}>{t.leftColSub}</span>
                  </div>

                  <div
                    key={`q-${veilCase}-${step === 0 ? "send" : "sent"}`}
                    className={clsx(
                      styles.msg,
                      styles.seq,
                      styles.seqShown,
                      step === 0 && styles.seqNow,
                      step === 0 && styles.msgArrive,
                    )}
                  >
                    <div className={styles.msgMeta}>
                      <span className={styles.msgWho}>
                        <span className={styles.avatarHuman}>L</span>
                        leo <span className={styles.msgHost}>Lab Server</span>
                      </span>
                      <span className={styles.msgTime}>00:00s</span>
                    </div>
                    <p className={styles.msgText}>{t.initialQText}</p>
                  </div>

                  <div
                    key={`p-${veilCase}-${step === 2 ? "send" : "sent"}`}
                    className={clsx(
                      styles.msg,
                      styles.seq,
                      step >= 2 && styles.seqShown,
                      step === 2 && styles.seqNow,
                      step === 2 && styles.msgArrive,
                      veilCase === "post" && styles.msgQuiet,
                    )}
                  >
                    <div className={styles.msgMeta}>
                      <span className={styles.msgWho}>
                        {veilCase === "post" ? (
                          <span className={styles.msgHost}>{activeVeil.interruptionHost}</span>
                        ) : (
                          <>
                            <span className={styles.avatarHuman}>
                              {activeVeil.interruptionWho[0].toUpperCase()}
                            </span>
                            {activeVeil.interruptionWho}{" "}
                            <span className={styles.msgHost}>{activeVeil.interruptionHost}</span>
                          </>
                        )}
                      </span>
                      <span className={styles.msgTime}>{activeVeil.interruptionTime}</span>
                    </div>
                    <p className={styles.msgText}>{activeVeil.interruptionText}</p>
                  </div>

                  <div
                    key={`${veilCase}-${step === 4 ? "live" : "wait"}`}
                    className={clsx(
                      styles.msg,
                      styles.seq,
                      step >= 4 && styles.seqShown,
                      step === 4 && styles.seqNow,
                      step === 4 && activeVeil.chatOutcomeWho && styles.msgFromVeil,
                      !activeVeil.chatOutcomeWho && styles.msgQuiet,
                    )}
                  >
                    <div className={styles.msgMeta}>
                      <span className={styles.msgWho}>
                        {activeVeil.chatOutcomeWho ? (
                          <>
                            <span className={styles.avatarAgent}>◆</span>
                            {activeVeil.chatOutcomeWho}
                          </>
                        ) : (
                          <span className={styles.msgHost}>
                            ✓ {locale === "zh-Hans" ? "圈子" : "Circle"}
                          </span>
                        )}
                      </span>
                      <span className={styles.msgTime}>00:08s</span>
                    </div>
                    <p className={styles.msgText}>{activeVeil.chatOutcomeText}</p>
                  </div>
                </div>

                {/* The veil itself, with what crosses it */}
                <div
                  className={clsx(
                    styles.veilSeam,
                    step === 4 && activeVeil.chatOutcomeWho && styles.veilSeamOpen,
                    step === 4 && !activeVeil.chatOutcomeWho && styles.veilSeamShut,
                  )}
                  aria-hidden="true"
                >
                  <span className={styles.veilSeamMark}>
                    {step === 4 ? (activeVeil.chatOutcomeWho ? "←" : "×") : "◌"}
                  </span>
                </div>

                {/* Right: the agent's private buffer */}
                <div className={styles.veilCol}>
                  <div className={styles.colHeader}>
                    <span className={styles.colTitle}>
                      <span className={styles.colIconVeil} aria-hidden="true" />
                      {t.rightColTitle}
                    </span>
                    <span className={styles.colSub}>{t.rightColSub}</span>
                  </div>

                  <div
                    className={clsx(
                      styles.draft,
                      styles.seq,
                      step >= 1 && styles.seqShown,
                      step === 1 && styles.seqNow,
                    )}
                  >
                    <div className={styles.draftHead}>
                      <span className={clsx(styles.statePill, step === 1 && styles.statePillOn)}>
                        {t.draftStageTitle}
                      </span>
                      <span className={styles.msgTime}>00:01s</span>
                    </div>
                    <p className={styles.draftText}>
                      {step >= 1 ? t.initialDraftText.slice(0, typedChars) : t.initialDraftText}
                      {step === 1 && playing && <span className={styles.typingCursor} />}
                    </p>
                  </div>

                  <div
                    className={clsx(
                      styles.draft,
                      styles.seq,
                      step >= 3 && styles.seqShown,
                      step === 3 && styles.seqNow,
                    )}
                  >
                    <div className={styles.draftHead}>
                      <span className={clsx(styles.statePill, step === 3 && styles.statePillOn)}>
                        {activeVeil.holdBadge}
                      </span>
                      <span className={styles.msgTime}>00:06s</span>
                    </div>
                    <p className={styles.draftNote}>{activeVeil.holdReason}</p>
                  </div>

                  <div
                    key={`final-${veilCase}-${step === 4 ? "fire" : "idle"}`}
                    className={clsx(
                      styles.draft,
                      styles.draftFinal,
                      styles.seq,
                      step >= 4 && styles.seqShown,
                      step === 4 && styles.seqNow,
                      step === 4 && activeVeil.chatOutcomeWho && styles.draftSent,
                      step === 4 && !activeVeil.chatOutcomeWho && styles.draftDropped,
                    )}
                  >
                    <div className={styles.draftHead}>
                      <span className={clsx(styles.statePill, step === 4 && styles.statePillOn)}>
                        {activeVeil.finalActionBadge}
                      </span>
                      <span className={styles.msgTime}>00:08s</span>
                    </div>
                    {activeVeil.strikeDraft && (
                      <p className={styles.draftStrike}>{activeVeil.strikeDraft}</p>
                    )}
                    <p className={styles.draftText}>{activeVeil.finalDraft}</p>
                  </div>
                </div>
              </div>
            </div>
          </div>
        </div>
      </section>

      {/* ── 03. CROSS-MACHINE HAND-OFF & REVERTIBLE EDITS ────────────── */}
      <section className={styles.section} id="handoff">
        <div className={styles.container}>
          <div className={styles.sectionHeader}>
            <div>
              <div className={styles.sectionEyebrow}>{t.handoffEyebrow}</div>
              <h2 className={styles.sectionTitle}>{t.handoffTitle}</h2>
              <p className={styles.sectionLead}>{t.handoffLead}</p>
            </div>
          </div>

          <ol className={styles.relay}>
            {t.handoffHops.map((hop, idx) => (
              <li key={idx} className={styles.relayStep}>
                <div className={styles.relayRail} aria-hidden="true">
                  <span className={styles.relayNum}>0{idx + 1}</span>
                  {idx < 2 && (
                    <span className={styles.relayLink}>
                      <span className={styles.relayLinkLabel}>{t.handoffBridges[idx]}</span>
                    </span>
                  )}
                </div>
                <div className={styles.relayCard}>
                  <div className={styles.relayHead}>
                    <span className={styles.relayActor}>
                      <span className={hop.isAgent ? styles.avatarAgent : styles.avatarHuman}>
                        {hop.initial}
                      </span>
                      {hop.isAgent ? `@${hop.actor}` : hop.actor}
                    </span>
                    <span className={styles.relayHost}>{hop.host}</span>
                  </div>
                  <p className={styles.relayBody}>{hop.body}</p>

                  {idx < 2 ? (
                    <pre className={styles.diff}>
                      {hop.diff.split("\n").map((line, k) => (
                        <span
                          key={k}
                          className={clsx(
                            styles.diffLine,
                            line.startsWith("+") && styles.diffAdd,
                            line.startsWith("- ") && styles.diffDel,
                            line.startsWith("->") && styles.diffNote,
                          )}
                        >
                          {line}
                        </span>
                      ))}
                    </pre>
                  ) : (
                    <div className={styles.historyMock}>
                      <div className={styles.historyTitle}>{t.history.title}</div>
                      <div className={styles.historyRow}>
                        <span className={styles.mockId}>3f9c</span>
                        <span className={styles.mockGrow}>
                          plan.md <span className={styles.mockMuted}>@codex · via @claude</span>
                        </span>
                      </div>
                      <div className={styles.historyActions}>
                        <span className={styles.historyBtn}>{t.history.keep}</span>
                        <span className={clsx(styles.historyBtn, styles.historyBtnHot)}>
                          {t.history.revert}
                        </span>
                      </div>
                      <code className={styles.historyCmd}>enox proposal revert 3f9c2a1b</code>
                      <p className={styles.historyNote}>{t.history.note}</p>
                    </div>
                  )}
                </div>
              </li>
            ))}
          </ol>
        </div>
      </section>

      {/* ── LORE: where the words come from ──────────────────────────── */}
      <section className={styles.lore} id="words" aria-labelledby="lore-title">
        <div className={styles.container}>
          <div className={styles.loreGrid}>
            <div className={styles.loreText}>
              <div className={styles.sectionEyebrow}>{t.lore.eyebrow}</div>
              <h2 id="lore-title" className={styles.loreTitle}>
                {t.lore.title}
              </h2>
              <p className={styles.loreBody}>{t.lore.body}</p>
              <p className={styles.loreNote}>{t.lore.note}</p>
            </div>
            <dl className={styles.loreWords}>
              <div className={styles.loreHead} aria-hidden="true">
                {t.lore.cols.map((c) => (
                  <span key={c}>{c}</span>
                ))}
              </div>
              {t.lore.words.map((w) => (
                <div key={w.word} className={styles.loreRow}>
                  <dt className={styles.loreWord}>{w.word}</dt>
                  <dd className={styles.loreThen}>{w.then}</dd>
                  <dd className={styles.loreNow}>{w.now}</dd>
                </div>
              ))}
            </dl>
          </div>
        </div>
      </section>

      {/* ── CLOSING CTA ──────────────────────────────────────────────── */}
      <section className={styles.closing}>
        <div className={styles.container}>
          <div className={styles.closingInner}>
            <CircleBadge circleId="research-lab" size={56} active />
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
              <Link
                href={localePath("/docs/guide/getting-started", locale)}
                className={styles.primaryCta}
              >
                {t.ctaStart} →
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
        </div>
      </section>
    </div>
  );
}
