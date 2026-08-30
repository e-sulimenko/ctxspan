export class ChatService {
  constructor(
    @InjectModel(ConversationEntity)
    private conversation,
  ) {}

  async list() {
    return this.conversation.findAll();
  }
}
