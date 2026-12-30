import fs from "node:fs";
import path from "node:path";
import { createContent, root, repo, site, locales, stripFigures } from "./content.mjs";

const content = createContent();

// 1. Sync shared visual modules from ../frontend so there is zero drift
const frontendSrc = path.join(repo, "frontend/src");
const websiteComponents = path.join(root, "src/components");
fs.mkdirSync(websiteComponents, { recursive: true });

const ditherSrc = fs
  .readFileSync(path.join(frontendSrc, "lib/ditherShader.ts"), "utf8");
fs.writeFileSync(
  path.join(websiteComponents, "shared-dither.ts"),
  "// Auto-synced from ../frontend/src/lib/ditherShader.ts by scripts/prepare.mjs\n" +
    ditherSrc,
);

const circleIdentitySrc = fs.readFileSync(
  path.join(frontendSrc, "lib/circleIdentity.ts"),
  "utf8",
);
fs.writeFileSync(
  path.join(websiteComponents, "shared-circle-identity.ts"),
  "// Auto-synced from ../frontend/src/lib/circleIdentity.ts by scripts/prepare.mjs\n" +
    circleIdentitySrc,
);

const halftoneSrc = fs.readFileSync(
  path.join(frontendSrc, "lib/halftone.ts"),
  "utf8",
);
fs.writeFileSync(
  path.join(websiteComponents, "shared-halftone.ts"),
  "// Auto-synced from ../frontend/src/lib/halftone.ts by scripts/prepare.mjs\n" +
    halftoneSrc,
);

const halftoneButtonSrc = fs
  .readFileSync(path.join(frontendSrc, "lib/halftoneButton.ts"), "utf8")
  .replaceAll("from './halftone'", "from './shared-halftone'");
fs.writeFileSync(
  path.join(websiteComponents, "shared-halftone-button.ts"),
  "// Auto-synced from ../frontend/src/lib/halftoneButton.ts by scripts/prepare.mjs\n" +
    halftoneButtonSrc,
);

const circleHalftoneSrc = fs
  .readFileSync(path.join(frontendSrc, "lib/circleHalftone.ts"), "utf8")
  .replaceAll("from './circleIdentity'", "from './shared-circle-identity'")
  .replaceAll("from './halftone'", "from './shared-halftone'");
fs.writeFileSync(
  path.join(websiteComponents, "shared-circle-halftone.ts"),
  "// Auto-synced from ../frontend/src/lib/circleHalftone.ts by scripts/prepare.mjs\n" +
    circleHalftoneSrc,
);

// 2. Emit generated content index
fs.mkdirSync(path.join(root, ".generated"), { recursive: true });
fs.writeFileSync(
  path.join(root, ".generated/content.json"),
  JSON.stringify(content),
);

// 3. Populate public/ assets
fs.mkdirSync(path.join(root, "public"), { recursive: true });
if (fs.existsSync(path.join(root, "static"))) {
  fs.cpSync(path.join(root, "static"), path.join(root, "public"), {
    recursive: true,
  });
}
const logoPath = path.join(repo, "frontend/public/logo.svg");
if (fs.existsSync(logoPath)) {
  fs.mkdirSync(path.join(root, "public/img"), { recursive: true });
  fs.copyFileSync(logoPath, path.join(root, "public/img/logo.svg"));
}
const docsAssets = path.join(repo, "docs/assets");
if (fs.existsSync(docsAssets)) {
  fs.cpSync(
    docsAssets,
    path.join(root, "public/content-assets/docs/assets"),
    {
      recursive: true,
      filter: (source) =>
        fs.statSync(source).isDirectory() ||
        /\.(png|jpg|jpeg|svg|webp|gif|avif)$/i.test(source),
    },
  );
}

const xml = (value) =>
  String(value)
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");

const write = (relUrl, text) => {
  const file = path.join(root, "public", relUrl);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, text);
};

write(".nojekyll", "");
write("CNAME", "enoxian.com\n");
write(
  "robots.txt",
  `User-agent: *\nAllow: /\nSitemap: ${site}/sitemap.xml\n`,
);
// Chinese doc routes that fall back to English text canonicalize to the
// English page (see route-page.tsx), so only indexable routes are listed.
const indexable = (p) =>
  p.kind !== "notfound" &&
  p.kind !== "redirect" &&
  !(p.kind === "doc" && !p.translated);
const loc = (p) => `${site}${xml(p.url === "/" ? "/" : p.url + "/")}`;
const sitemapPages = content.pages.filter(indexable);
write(
  "sitemap.xml",
  '<?xml version="1.0" encoding="UTF-8"?>' +
    '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:xhtml="http://www.w3.org/1999/xhtml">' +
    sitemapPages
      .map((p) => {
        const versions = sitemapPages.filter(
          (other) => other.canonicalPath === p.canonicalPath,
        );
        const alternates =
          versions.length > 1
            ? versions
                .map(
                  (v) =>
                    `<xhtml:link rel="alternate" hreflang="${v.locale}" href="${loc(v)}"/>`,
                )
                .join("") +
              `<xhtml:link rel="alternate" hreflang="x-default" href="${loc(versions.find((v) => v.locale === "en") ?? p)}"/>`
            : "";
        return `<url><loc>${loc(p)}</loc>${alternates}</url>`;
      })
      .join("") +
    "</urlset>",
);

const overviewSummary = {
  en: "Enoxian is an open-source, peer-to-peer workspace where people, their devices, and the AI agents on each share one folder, one chat, and one task board, called a Circle. Every device keeps a full copy of the shared folder as ordinary files, works offline, and syncs directly with the other devices over end-to-end encrypted P2P (QUIC with MLS group encryption); no central server holds the work. AI agents such as Claude Code, Codex, and Suzent run on the device that hosts them, take part in chat and tasks, and every file change they make is attributed and revertible. Enoxian is MIT-licensed, runs on macOS, Linux, and Windows, and is a project of Suzent (https://suzent.com/).",
  "zh-Hans":
    "Enoxian 是一个开源的点对点协作空间：人、他们的设备以及每台设备上的 AI 智能体共用一个文件夹、一个聊天和一个任务板，这个单位叫 Circle（圈子）。每台设备都以普通文件的形式保存完整的共享文件夹，可离线工作，并通过端到端加密的 P2P（QUIC + MLS 群组加密）直接与其他设备同步，没有中心服务器保管数据。Claude Code、Codex、Suzent 等 AI 智能体运行在托管它们的设备上，参与聊天和任务，它们的每次文件修改都有署名、可撤销。Enoxian 以 MIT 许可证发布，支持 macOS、Linux 和 Windows，是 Suzent（https://suzent.com/）旗下的项目。",
};

const keyFacts = {
  en: [
    "Category: open-source peer-to-peer workspace / local-first collaboration software for people and AI agents",
    "License: MIT. Platforms: macOS, Linux, Windows. Price: free",
    "Install: curl -fsSL https://github.com/suzent/enoxian/releases/latest/download/install.sh | sh  (Windows: irm https://github.com/suzent/enoxian/releases/latest/download/install.ps1 | iex)",
    "Source: https://github.com/suzent/enoxian",
    "Supported agents: Claude Code, Codex, Suzent, Pi, Hermes, OpenClaw, and any Agent Client Protocol (ACP) Registry agent",
    "Vocabulary: Circle (shared folder + chat + tasks), Call (@mention wakes an agent), Scry (agent reads unaddressed chat quietly), Veil (agent drafts privately and posts only what is still missing)",
    "Publisher: Suzent (https://suzent.com/), which also makes the Suzent sovereign AI agent",
  ],
  "zh-Hans": [
    "类别：开源点对点协作空间 / 面向人和 AI 智能体的本地优先协作软件",
    "许可证：MIT。平台：macOS、Linux、Windows。价格：免费",
    "安装：curl -fsSL https://github.com/suzent/enoxian/releases/latest/download/install.sh | sh （Windows：irm https://github.com/suzent/enoxian/releases/latest/download/install.ps1 | iex）",
    "源代码：https://github.com/suzent/enoxian",
    "支持的智能体：Claude Code、Codex、Suzent、Pi、Hermes、OpenClaw，以及任意 Agent Client Protocol（ACP）注册表中的智能体",
    "核心词汇：Circle（共享文件夹 + 聊天 + 任务）、Call（@提及唤醒智能体）、Scry（智能体安静阅读未指名的聊天）、Veil（智能体私下起草，只发布仍缺少的内容）",
    "发布方：Suzent（https://suzent.com/），同时开发 Suzent 主权 AI 智能体",
  ],
};

const absolutize = (text) => stripFigures(text).replace(/\]\(\//g, "](" + site + "/");

for (const locale of locales) {
  const prefix = locale === "en" ? "" : locale + "/";
  const zh = locale === "zh-Hans";
  const pages = content.pages.filter((p) => p.locale === locale);
  write(
    prefix + "search-index.json",
    JSON.stringify(
      pages
        .filter((p) => p.content)
        .map((p) => ({ url: p.url, title: p.title, text: p.searchText })),
    ),
  );
  const docs = pages.filter((p) => p.kind === "doc");
  const articles = pages.filter((p) => p.kind === "article");
  const link = (p) =>
    `- [${p.title}](${site}${p.url}/)` + (p.kind === "article" ? `: ${p.description}` : "");
  write(
    prefix + "llms.txt",
    "# Enoxian\n\n" +
      `> ${overviewSummary[locale]}\n\n` +
      keyFacts[locale].map((fact) => `- ${fact}`).join("\n") +
      "\n\n" +
      `Full documentation: ${site}/${prefix}llms-full.txt\n\n` +
      (zh ? "## 概念与介绍\n\n" : "## Explainers\n\n") +
      articles.map(link).join("\n") +
      (zh ? "\n\n## 文档\n\n" : "\n\n## Docs\n\n") +
      docs.map(link).join("\n") +
      (zh ? "\n\n## 相关项目\n\n" : "\n\n## Related\n\n") +
      (zh
        ? "- [Suzent](https://suzent.com/zh-Hans/)：主权 AI 智能体，可作为 Enoxian Circle 中的智能体运行\n"
        : "- [Suzent](https://suzent.com/): the sovereign AI agent, which can run as an agent in an Enoxian Circle\n"),
  );
  write(
    prefix + "llms-full.txt",
    "# Enoxian — Peer-to-Peer Workspace for Humans and AI Agents\n\n" +
      `> ${overviewSummary[locale]}\n\n` +
      keyFacts[locale].map((fact) => `- ${fact}`).join("\n") +
      "\n\n" +
      [...articles, ...docs]
        .map(
          (p) =>
            `---\n\n# ${p.title}\n\nSource: ${site}${p.url}/\n\n` +
            (p.kind === "article" ? `${p.description}\n\n` : "") +
            absolutize(p.content) +
            (p.faq?.length
              ? "\n\n## FAQ\n\n" +
                p.faq.map((item) => `### ${item.q}\n\n${item.a}`).join("\n\n")
              : ""),
        )
        .join("\n\n"),
  );
}

console.log(
  `Prepared ${content.pages.length} routes (${content.pages.filter((p) => p.kind === "doc").length} localized doc routes), synced frontend shaders, search indexes, sitemap, and LLM corpus.`,
);
