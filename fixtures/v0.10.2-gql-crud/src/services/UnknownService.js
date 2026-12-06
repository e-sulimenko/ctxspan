class UnknownService {
  constructor(contextQuery) {
    this.contextQuery = contextQuery;
  }

  async list(query) {
    return [];
  }
}

module.exports = UnknownService;
