import { useQuery } from "@apollo/react-hooks";
import { COUNTER_QUERY } from "./docs";

export function ServerCounter() {
  useQuery(COUNTER_QUERY);
  return <span />;
}
