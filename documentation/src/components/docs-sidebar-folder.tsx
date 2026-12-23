"use client";

import type { Folder } from "fumadocs-core/page-tree";
import {
  SidebarFolder,
  SidebarFolderContent,
  SidebarFolderTrigger,
  SidebarItem,
} from "fumadocs-ui/components/sidebar/base";
import { useTreePath } from "fumadocs-ui/contexts/tree";
import { usePathname } from "next/navigation";
import type { ReactNode } from "react";

const controlClass =
  "flex items-center gap-2 rounded-lg p-2 text-start text-fd-muted-foreground transition-colors hover:bg-fd-accent/50 hover:text-fd-accent-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-fd-ring [&_svg]:size-4 [&_svg]:shrink-0";

export function DocsSidebarFolder({
  item,
  children,
}: {
  item: Folder;
  children: ReactNode;
}) {
  const path = useTreePath();
  const pathname = usePathname();
  const label = typeof item.name === "string" ? item.name : "section";

  return (
    <SidebarFolder
      active={path.includes(item)}
      defaultOpen={item.defaultOpen}
      collapsible={item.collapsible}
    >
      <div className="flex items-start gap-0.5">
        {item.index ? (
          <>
            <SidebarItem
              href={item.index.url}
              external={item.index.external}
              active={pathname === item.index.url}
              className={`${controlClass} min-w-0 flex-1 wrap-anywhere data-[active=true]:bg-fd-primary/10 data-[active=true]:text-fd-primary`}
            >
              {item.icon}
              {item.name}
            </SidebarItem>
            <SidebarFolderTrigger
              aria-label={`Toggle ${label}`}
              className={`${controlClass} shrink-0`}
            />
          </>
        ) : (
          <SidebarFolderTrigger className={`${controlClass} w-full`}>
            {item.icon}
            {item.name}
          </SidebarFolderTrigger>
        )}
      </div>
      <SidebarFolderContent className="relative flex flex-col gap-0.5 pt-0.5 before:absolute before:inset-y-1 before:inset-s-2.5 before:w-px before:bg-fd-border">
        {children}
      </SidebarFolderContent>
    </SidebarFolder>
  );
}
