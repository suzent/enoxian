// Site-wide JSON-LD. The Suzent organization and the Suzent agent keep the
// same @id values that suzent.com publishes, so search engines and answer
// engines join the two sites into one entity graph.

export const SITE = "https://enoxian.com";
export const SUZENT_ORG_ID = "https://suzent.com/#organization";
export const SUZENT_SOFTWARE_ID = "https://suzent.com/#software";
export const SOFTWARE_ID = `${SITE}/#software`;
export const WEBSITE_ID = `${SITE}/#website`;

export const identity = {
  "@context": "https://schema.org",
  "@graph": [
    {
      "@type": "Organization",
      "@id": SUZENT_ORG_ID,
      name: "Suzent",
      url: "https://suzent.com/",
      logo: "https://suzent.com/img/logo.svg",
      sameAs: ["https://github.com/suzent", "https://github.com/cyzus/suzent"],
    },
    {
      "@type": "SoftwareApplication",
      "@id": SOFTWARE_ID,
      name: "Enoxian",
      alternateName: ["enoxian", "enox"],
      description:
        "Enoxian is an open-source, peer-to-peer workspace where people, their devices, and the AI agents on each share one folder, one chat, and one task board. Every device keeps a full copy of the shared folder, works offline, and syncs directly over end-to-end encrypted P2P, with no central server holding the work.",
      url: `${SITE}/`,
      applicationCategory: "DeveloperApplication",
      applicationSubCategory: "Collaboration software",
      operatingSystem: "macOS, Linux, Windows",
      codeRepository: "https://github.com/suzent/enoxian",
      downloadUrl: "https://github.com/suzent/enoxian/releases/latest",
      installUrl: `${SITE}/docs/guide/getting-started/`,
      softwareHelp: `${SITE}/docs/`,
      license: "https://opensource.org/licenses/MIT",
      isAccessibleForFree: true,
      offers: { "@type": "Offer", price: "0", priceCurrency: "USD" },
      publisher: { "@id": SUZENT_ORG_ID },
      brand: { "@id": SUZENT_ORG_ID },
      featureList: [
        "Peer-to-peer shared folder of ordinary files, synced without a central server",
        "Works offline; changes sync when devices reconnect",
        "End-to-end encrypted sync over QUIC with MLS group encryption",
        "Shared chat and task board for people and AI agents",
        "Task claims and advisory file locks for parallel work",
        "Attributed, revertible history of every file change",
        "Runs Claude Code, Codex, Suzent and any Agent Client Protocol (ACP) agent on the device that hosts it",
      ],
      keywords:
        "peer-to-peer workspace, local-first collaboration, P2P file sync, shared folder, end-to-end encrypted collaboration, self-hosted collaboration, AI agent collaboration, multi-agent workspace, Claude Code collaboration, Agent Client Protocol",
      isRelatedTo: { "@id": SUZENT_SOFTWARE_ID },
      sameAs: ["https://github.com/suzent/enoxian"],
    },
    {
      "@type": "SoftwareApplication",
      "@id": SUZENT_SOFTWARE_ID,
      name: "Suzent",
      url: "https://suzent.com/",
      publisher: { "@id": SUZENT_ORG_ID },
    },
    {
      "@type": "WebSite",
      "@id": WEBSITE_ID,
      name: "Enoxian",
      url: `${SITE}/`,
      inLanguage: ["en", "zh-Hans"],
      publisher: { "@id": SUZENT_ORG_ID },
      about: { "@id": SOFTWARE_ID },
    },
  ],
};

export function jsonLd(value: unknown): string {
  return JSON.stringify(value).replace(/</g, "\\u003c");
}
