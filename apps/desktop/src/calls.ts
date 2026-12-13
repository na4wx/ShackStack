/** Words shaped like a callsign. */
export const CALL = /\b([A-Z0-9]{1,3}[0-9][A-Z]{1,4}(?:\/[A-Z0-9]+)?)\b/;
/** A four-character grid square; RR73 is a sign-off, not a place. */
export const GRID = /\b(?!RR73\b)([A-R]{2}[0-9]{2})\b/;
