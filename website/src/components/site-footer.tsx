import Link from "next/link";
import { localePath, type Locale } from "@/lib/locales";
import { messages } from "@/lib/messages";

export function SiteFooter({ locale }: { locale: Locale }) {
  const text = messages(locale);
  return (
    <footer className="site-footer">
      <span>© {new Date().getFullYear()} ENOXIAN · MIT LICENSE</span>
      <a href={locale === "zh-Hans" ? "https://suzent.com/zh-Hans/" : "https://suzent.com/"}>
        {locale === "zh-Hans" ? "Suzent 出品 ↗" : "A Suzent project ↗"}
      </a>
      <Link href={localePath("/docs", locale)}>{text.docs}</Link>
      <Link href={localePath("/peer-to-peer-workspace", locale)}>
        {locale === "zh-Hans" ? "点对点协作" : "P2P workspace"}
      </Link>
      <Link href={localePath("/ai-agent-collaboration", locale)}>
        {locale === "zh-Hans" ? "AI 智能体协作" : "AI agents"}
      </Link>
      <Link href={localePath("/docs/concepts/security", locale)}>
        {locale === "zh-Hans" ? "隐私与安全" : "Security"}
      </Link>
      <a
        href="https://github.com/suzent/enoxian/releases/latest"
        target="_blank"
        rel="noopener noreferrer"
      >
        Releases ↗
      </a>
      <a
        href="https://github.com/suzent/enoxian"
        target="_blank"
        rel="noopener noreferrer"
      >
        GitHub ↗
      </a>
    </footer>
  );
}
