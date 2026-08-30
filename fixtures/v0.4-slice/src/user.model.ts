@Table({ tableName: 'users' })
export class User {
  email: string;
}

@Table
export class SkipModel {
  id: number;
}
