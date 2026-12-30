import { DocsLayout } from "fumadocs-ui/layouts/docs";
import { DocsSidebarFolder } from "@/components/docs-sidebar-folder";
import { VisitorCounter } from "@/components/visitor-counter";
import { baseOptions } from "@/lib/layout.shared";
import { source } from "@/lib/source";

export default function Layout({ children }: LayoutProps<"/docs">) {
  return (
    <DocsLayout
      tree={source.getPageTree()}
      sidebar={{
        components: { Folder: DocsSidebarFolder },
        footer: <VisitorCounter />,
      }}
      {...baseOptions()}
    >
      {children}
    </DocsLayout>
  );
}
