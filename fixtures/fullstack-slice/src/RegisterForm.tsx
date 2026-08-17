import { UserCard } from './UserCard';
import { useAuth } from './useAuth';

export function RegisterForm() {
  useAuth();
  return <UserCard />;
}
