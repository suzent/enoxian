import type { ReactNode } from "react";
import type { Metadata } from "next";
import { Providers } from "@/components/providers";
import type { Locale } from "@/lib/locales";
import { identity, jsonLd } from "@/lib/identity";
import "../app/global.css";

export const metadata: Metadata = {
  metadataBase: new URL("https://enoxian.com"),
  title: {
    default: "Enoxian — Where Humans and Agents Collaborate",
    template: "%s · Enoxian",
  },
  description:
    "Open-source peer-to-peer workspace for people and AI agents: one shared folder, chat, and task board across your team's machines. Local-first, end-to-end encrypted, no central server.",
  applicationName: "Enoxian",
  authors: [{ name: "Suzent", url: "https://suzent.com/" }],
  publisher: "Suzent",
  icons: { icon: "/img/logo.svg" },
  openGraph: {
    type: "website",
    siteName: "Enoxian",
    images: ["/content-assets/docs/assets/banner.png"],
  },
  twitter: {
    card: "summary_large_image",
    images: ["/content-assets/docs/assets/banner.png"],
  },
};

export function RootLayout({
  children,
  locale,
}: {
  children: ReactNode;
  locale: Locale;
}) {
  return (
    <html lang={locale} suppressHydrationWarning>
      <head>
        <script
          dangerouslySetInnerHTML={{
            __html:
              "document.documentElement.dataset.tone='ink';try{localStorage.removeItem('enox-tone');}catch(e){}",
          }}
        />
        <link rel="preconnect" href="https://fonts.googleapis.com" />
        <link
          rel="preconnect"
          href="https://fonts.gstatic.com"
          crossOrigin="anonymous"
        />
        <link
          href="https://fonts.googleapis.com/css2?family=Inter:wght@400;500;600;700&family=JetBrains+Mono:wght@400;500;600;700&display=swap"
          rel="stylesheet"
        />
      </head>
      <body className="flex min-h-screen flex-col">
        <script
          type="application/ld+json"
          dangerouslySetInnerHTML={{
            __html: jsonLd(identity),
          }}
        />
        <Providers>{children}</Providers>
      </body>
    </html>
  );
}
