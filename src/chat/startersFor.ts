import type { EntitySchema, FieldDescriptor } from "../ipc/types";
import { type RecordView, isOnlyChoice } from "../outcome/model";
import { plainName } from "./context";

/** As it is inside a sentence. A second capital means that the first one belongs to it. */
const inSentence = (words: string) =>
  /^\p{Lu}\p{Lu}/u.test(words) ? words : words.charAt(0).toLowerCase() + words.slice(1);

/** Ways to begin a message about someone, from what this record lets you change. */
export function startersFor(
  name: string,
  { fields }: EntitySchema,
  { record, limits, outcome }: RecordView,
): readonly string[] {
  const canChange = (field: FieldDescriptor) => {
    const value = record.fields[field.name];
    if (!value || field.constraints.readonly) return false;
    return !isOnlyChoice(limits[field.name], value, value);
  };
  const open = fields.filter(canChange);
  const isMember = ({ display }: FieldDescriptor) => typeof display?.member === "number";
  const { x_field, y_field } = outcome?.place ?? {};
  const canMove = [x_field, y_field].every((half) => open.some((field) => field.name === half));
  const hasLook = open.some((field) => field.display?.picture && !isMember(field));
  const group = open.find((field) => isMember(field) && field.display?.group)?.display?.group;
  const who = plainName(name);
  return [
    ...(canMove ? [`Move ${who}…`] : []),
    ...(hasLook ? [`Change how ${who} looks…`] : []),
    ...(group ? [`Change ${who}'s ${inSentence(plainName(group))}…`] : []),
  ];
}
