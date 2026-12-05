class OrderService {
  constructor(contextQuery) {
    super('Order', contextQuery);
  }

  async getById(id) {
    return this._model.findOne({id}).lean().exec();
  }

  async createOrder(props) {
    return this._model.create(props);
  }
}

module.exports = OrderService;
