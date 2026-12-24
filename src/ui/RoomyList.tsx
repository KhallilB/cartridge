import { type ComponentPropsWithoutRef, useRef } from "react";
import { useMakeRoom } from "./useMakeRoom";

/** An ordered list whose rows make room together when one joins or leaves. */
export function RoomyList(props: ComponentPropsWithoutRef<"ol">) {
  const list = useRef<HTMLOListElement>(null);
  useMakeRoom(list);
  return <ol ref={list} {...props} />;
}
