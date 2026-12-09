import type { Page } from "@/lib/content";
import { Markdown } from "./markdown";
import { figures } from "./figures";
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
          {(page.content ?? "")
            .split(/^:::figure ([a-z-]+)[ \t]*$/m)
            .map((part, i) => {
              // split() with a capture group alternates text, name, text, ...
              if (i % 2 === 0) {
                return part.trim() ? <Markdown key={i} content={part} /> : null;
              }
              const Figure = figures[part];
              if (!Figure) throw new Error(`Unknown figure: ${part}`);
              return <Figure key={i} locale={page.locale} />;
            })}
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
