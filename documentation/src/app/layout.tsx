import { Analytics } from "@vercel/analytics/next";
import { RootProvider } from "fumadocs-ui/provider/next";
import "./global.css";
import type { Metadata } from "next";
import { bownDescription, bownSupport, siteUrl } from "@/lib/shared";

export const metadata: Metadata = {
  metadataBase: siteUrl,
  title: {
    default: "Bown | Command-line toolkit for GPUI developers",
    template: "%s | Bown",
  },
  description: `${bownDescription} ${bownSupport}`,
};

export default function Layout({ children }: LayoutProps<"/">) {
  return (
    <html lang="en" className="font-sans" suppressHydrationWarning>
      <body className="flex flex-col min-h-screen">
        <RootProvider>{children}</RootProvider>
        <Analytics />
      </body>
    </html>
  );
}
