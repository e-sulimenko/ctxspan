class AccountService {
  constructor(contextQuery) {
    super('Account', contextQuery);
  }

  async count(query) {
    return this._model.countDocuments(query).exec();
  }

  async getById(id) {
    return this._model.findOne({id}).lean().exec();
  }
}

module.exports = AccountService;
