const OrderType = require('../types/OrderType');
const {queryMixin} = require('../../helpers/crudSchemaMixins');

module.exports = {
  ...queryMixin({
    commonResolve(parent, args, context) {
      return context;
    },
    type: OrderType,
    pickedQueries: ['list'],
  }),
};
