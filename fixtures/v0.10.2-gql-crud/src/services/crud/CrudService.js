class CrudService {
  constructor(modelName, contextQuery) {
    this.modelName = modelName;
    this.contextQuery = contextQuery;
  }

  async list(query) {
    return [];
  }

  async get(query) {
    return null;
  }
}

module.exports = CrudService;
