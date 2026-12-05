@Entity({ name: "users" })
export class User {
  @PrimaryGeneratedColumn()
  id: number;

  @Column({ name: "email_address" })
  email: string;

  @Column()
  name: string;

  @OneToMany(() => Post, (p) => p.user)
  posts: Post[];
}

export class Post {}
