import { createContext } from "react";

/** The suggestion that is reviewed on the map, whose other cards fold to one line meanwhile. */
export const ReviewedOnMap = createContext<string | null>(null);
