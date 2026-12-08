import type { Page } from "@/lib/content";
import { Markdown } from "./markdown";
import { SiteNav } from "./site-nav";
import { SiteFooter } from "./site-footer";

/** A standalone explainer page (see website/content/). */
export async function Article({ page }: { page: Page }) {
  const isZh = page.locale === "zh-Hans";
  return (
    <>
      <SiteNav />
      <main className="editorial article">
        {page.eyebrow && <div className="eyebrow">{page.eyebrow}</div>}
        <h1>{page.title}</h1>
        <p className="article-lead">{page.description}</p>
        <div className="prose article-body">
          <Markdown content={page.content ?? ""} />
        </div>
        {page.faq && page.faq.length > 0 && (
          <section className="article-faq" aria-labelledby="faq">
            <h2 id="faq">{isZh ? "常见问题" : "Frequently asked questions"}</h2>
            {page.faq.map((item) => (
              <details key={item.q}>
                <summary>{item.q}</summary>
                <p>{item.a}</p>
              </details>
            ))}
          </section>
        )}
      </main>
      <SiteFooter locale={page.locale} />
    </>
  );
}
