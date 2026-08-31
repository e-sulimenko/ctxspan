import { useSelector } from "react-redux";

export function Counter() {
  const n = useSelector((state) => state.counter.n);
  return n;
}
