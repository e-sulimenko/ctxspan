import { useQuery } from '@apollo/client';
import { ProjectsDocument } from './gql/documents';

export function Page() {
  const { data } = useQuery(ProjectsDocument);

  return <span>{data?.project?.id}</span>;
}
