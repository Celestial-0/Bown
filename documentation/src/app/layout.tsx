import { RootProvider } from "fumadocs-ui/provider/next";
import "./global.css";
import type { Metadata } from "next";
import { siteUrl } from "@/lib/shared";

export const metadata: Metadata = {
  metadataBase: siteUrl,
  title: {
    default: "Bown — tools for the GPUI ecosystem",
    template: "%s | Bown",
  },
  description:
    "Bown is a GPUI developer toolkit. Its current workflow prepares and checks unsigned release candidates from prebuilt Windows x64 files.",
};

export default function Layout({ children }: LayoutProps<"/">) {
  return (
    <html lang="en" className="font-sans" suppressHydrationWarning>
      <body className="flex flex-col min-h-screen">
        <RootProvider>{children}</RootProvider>
      </body>
    </html>
  );
}
