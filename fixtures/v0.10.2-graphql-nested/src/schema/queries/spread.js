const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {OrderType} = require('../types/OrderType');

// `...require('./r/extra')`: the target module supplies `calcReport`.
module.exports = {
  ...queryMixin({
    type: OrderType,
    extensions: {
      ...require('./r/extra'),
    },
  }),
};
