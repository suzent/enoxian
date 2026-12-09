import type { Page } from "./content";
import { pages } from "./content";
import { SITE, SOFTWARE_ID, SUZENT_ORG_ID, WEBSITE_ID } from "./identity";
import { messages } from "./messages";

const abs = (url: string) => SITE + (url === "/" ? "/" : url + "/");

function breadcrumbs(page: Page) {
  const text = messages(page.locale);
  const home = page.locale === "en" ? "/" : "/zh-Hans";
  const trail: { name: string; url: string }[] = [{ name: "Enoxian", url: home }];
  const segments = page.url.split("/").filter(Boolean);
  // Walk every ancestor route that exists as a page (e.g. /docs, /docs/guide).
  for (let i = 1; i < segments.length; i++) {
    const url = "/" + segments.slice(0, i).join("/");
    if (url === home) continue;
    const parent = pages.find((p) => p.url === url);
    if (parent) {
      trail.push({
        name: url.endsWith("/docs") ? text.docs : parent.categoryTitle || parent.title,
        url,
      });
    }
  }
  trail.push({ name: page.categoryTitle || page.title, url: page.url });
  return {
    "@type": "BreadcrumbList",
    "@id": abs(page.url) + "#breadcrumb",
    itemListElement: trail.map((item, index) => ({
      "@type": "ListItem",
      position: index + 1,
      name: item.name,
      item: abs(item.url),
    })),
  };
}

/** Page-level JSON-LD; the site-wide entity graph lives in the root layout. */
export function pageStructuredData(page: Page) {
  if (page.kind === "notfound" || page.kind === "redirect" || page.kind === "home") {
    return null;
  }
  const url = abs(page.url);
  const inLanguage = page.translated ? page.locale : "en";
  const graph: Record<string, unknown>[] = [breadcrumbs(page)];

  if (page.kind === "article") {
    graph.push({
      "@type": "WebPage",
      "@id": url + "#webpage",
      url,
      name: page.title,
      description: page.description,
      inLanguage,
      isPartOf: { "@id": WEBSITE_ID },
      about: { "@id": SOFTWARE_ID },
      publisher: { "@id": SUZENT_ORG_ID },
      breadcrumb: { "@id": url + "#breadcrumb" },
      ...(page.term ? { mainEntity: { "@id": url + "#term" } } : {}),
    });
    if (page.term) {
      graph.push({
        "@type": "DefinedTerm",
        "@id": url + "#term",
        name: page.term,
        alternateName: page.alternateNames,
        description: page.faq?.[0]?.a ?? page.description,
        url,
        inDefinedTermSet: {
          "@type": "DefinedTermSet",
          "@id": `${SITE}/#glossary`,
          name: "Enoxian glossary",
          url: `${SITE}/docs/concepts/concepts/`,
        },
      });
    }
    if (page.faq?.length) {
      graph.push({
        "@type": "FAQPage",
        "@id": url + "#faq",
        url,
        inLanguage,
        mainEntity: page.faq.map((item) => ({
          "@type": "Question",
          name: item.q,
          acceptedAnswer: { "@type": "Answer", text: item.a },
        })),
      });
    }
  } else {
    graph.push({
      "@type": page.kind === "doc" ? "TechArticle" : "CollectionPage",
      "@id": url + "#webpage",
      url,
      headline: page.title,
      name: page.title,
      description: page.description,
      inLanguage,
      isPartOf: { "@id": WEBSITE_ID },
      about: { "@id": SOFTWARE_ID },
      publisher: { "@id": SUZENT_ORG_ID },
      breadcrumb: { "@id": url + "#breadcrumb" },
    });
  }

  return { "@context": "https://schema.org", "@graph": graph };
}
