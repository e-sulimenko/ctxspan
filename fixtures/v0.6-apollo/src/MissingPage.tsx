import { useQuery } from "@apollo/client";

export function MissingPage() {
  useQuery(MissingDocument);
  return <div />;
}
