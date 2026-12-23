import { useCallback } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { useNav } from "@/app/nav";
import { api, type NoteLink } from "@/shared/ipc";
import { openStudio } from "./open";

/** openNote 默认是右侧的阅读器；阅读器自己传「接着读」 */
export function useOpenStudio() {
  const nav = useNav();
  const client = useQueryClient();
  return useCallback(
    (n: Pick<NoteLink, "kind" | "key">, current: () => boolean, openNote: (path: string) => void = nav.openNote) =>
      openStudio(n, current, {
        chats: () => client.fetchQuery({ queryKey: ["chats"], queryFn: api.chatList }),
        maps: api.mapsList,
        openChat: (uid) => nav.openChat({ kind: "chat", uid }),
        openMap: nav.openMap,
        openLab: nav.openLab,
        openReport: (key) => api.reportsOpenLatest(key),
        openDeck: (key) => api.decksOpenLatest(key),
        openFile: api.studioOpenFile,
        openNote: (path) => openNote(path),
      }).catch((error) => {
        if (current()) nav.say(String(error));
      }),
    [nav, client],
  );
}
