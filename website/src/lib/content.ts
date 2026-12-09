import data from "../../.generated/content.json";
import type { Locale } from "./locales";

export type PageKind =
  | "redirect"
  | "doc"
  | "category"
  | "article"
  | "home"
  | "notfound";

export interface Page {
  kind: PageKind;
  url: string;
  canonicalPath: string;
  title: string;
  categoryTitle?: string;
  description?: string;
  redirectTo?: string;
  locale: Locale;
  content?: string;
  source?: string;
  translated: boolean;
  relative?: string;
  directory?: string;
  isCategoryIndex?: boolean;
  position?: number;
  collapsed?: boolean;
  toc?: { title: string; url: string; depth: number }[];
  searchText?: string;
  eyebrow?: string;
  term?: string;
  alternateNames?: string[];
  faq?: { q: string; a: string }[];
}

export const pages = data.pages as Page[];

export function getPage(url: string): Page | undefined {
  return pages.find((page) => page.url === (url.replace(/\/$/, "") || "/"));
}

/** The same page in another locale, if it exists. */
export function counterpart(page: Page, locale: Locale): Page | undefined {
  return pages.find(
    (p) => p.locale === locale && p.canonicalPath === page.canonicalPath,
  );
}

/**
 * A page worth indexing in its own right. Chinese doc routes that only fall
 * back to the English text are duplicates of the English page.
 */
export function isIndexable(page: Page): boolean {
  if (page.kind === "notfound" || page.kind === "redirect") return false;
  return !(page.kind === "doc" && !page.translated);
}
