import { DocRedirect } from "@/components/doc-redirect";
import type { Metadata } from "next";
import Link from "next/link";
import { notFound } from "next/navigation";
import { counterpart, getPage, isIndexable } from "@/lib/content";
import { jsonLd } from "@/lib/identity";
import { pageStructuredData } from "@/lib/structured-data";
import { Article } from "@/components/article";
import { localePath } from "@/lib/locales";
import { messages } from "@/lib/messages";
import Home from "@/components/landing/Home";
import { Document } from "@/components/document";
import { SiteNav } from "@/components/site-nav";
import { SiteFooter } from "@/components/site-footer";

const SOCIAL_IMAGE = "/content-assets/docs/assets/banner.png";

type Props = { params: Promise<{ path?: string[] }> };

export async function generateMetadata({ params }: Props): Promise<Metadata> {
  const page = getPage("/" + ((await params).path ?? []).join("/"));
  if (!page) return {};
  const isZh = page.locale === "zh-Hans";
  const slash = (url: string) => (url === "/" ? "/" : url + "/");
  const en = counterpart(page, "en");
  const zh = counterpart(page, "zh-Hans");
  // A Chinese route that only falls back to the English text points search
  // engines at the English original instead of competing with it.
  const canonical = page.redirectTo
    ? page.redirectTo.split("#")[0]
    : isIndexable(page) || !en
      ? slash(page.url)
      : slash(en.url);
  const languages: Record<string, string> = {};
  if (en && isIndexable(en)) {
    languages.en = slash(en.url);
    languages["x-default"] = slash(en.url);
  }
  if (zh && isIndexable(zh)) languages["zh-Hans"] = slash(zh.url);

  return {
    title: page.kind === "home" ? { absolute: page.title } : page.title,
    description: page.description,
    alternates: {
      canonical,
      ...(isIndexable(page) && languages.en && languages["zh-Hans"]
        ? { languages }
        : {}),
    },
    openGraph: {
      title: page.title,
      description: page.description,
      url: canonical,
      locale: isZh ? "zh_CN" : "en_US",
      type: page.kind === "home" ? "website" : "article",
      // Page-level openGraph/twitter replace the root layout's, so repeat
      // the card image here.
      siteName: "Enoxian",
      images: [SOCIAL_IMAGE],
    },
    twitter: {
      card: "summary_large_image",
      title: page.title,
      description: page.description,
      images: [SOCIAL_IMAGE],
    },
    ...(page.kind === "notfound" || page.kind === "redirect"
      ? { robots: { index: false, follow: true } }
      : {}),
  };
}

export default async function Page({ params }: Props) {
  const page = getPage("/" + ((await params).path ?? []).join("/"));
  if (!page) notFound();
  if (page.kind === "redirect") return <DocRedirect target={page.redirectTo!} />;
  const text = messages(page.locale);
  if (page.kind === "home") {
    return (
      <>
        <Home locale={page.locale} />
        <SiteFooter locale={page.locale} />
      </>
    );
  }
  const structured = pageStructuredData(page);
  const ld = structured && (
    <script
      type="application/ld+json"
      dangerouslySetInnerHTML={{ __html: jsonLd(structured) }}
    />
  );
  if (page.kind === "article") {
    return (
      <>
        {ld}
        <Article page={page} />
      </>
    );
  }
  if (page.kind === "doc" || page.kind === "category") {
    return (
      <>
        {ld}
        <Document page={page} />
      </>
    );
  }
  return (
    <>
      <SiteNav />
      <main className="editorial">
        <h1>404</h1>
        <p>{text.notFound}</p>
        <Link href={localePath("/", page.locale)}>{text.home} →</Link>
      </main>
      <SiteFooter locale={page.locale} />
    </>
  );
}
